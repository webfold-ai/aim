// Rivet fork task `s3` — mounts sangdb-core's S3 face (`sangdb_core::s3::router`) at the server
// root, path-style, over a real `Lorelake`, so the unmodified `aws-sdk-s3` s3chaos harness can
// drive it. The face's handlers are the verbatim lift in `../src/s3.rs`.
//
//   sangdb-s3-server <bind-addr> [--auth <access_key>] [--seal <dir>] [--load <dir>]
//
// `--seal <dir>` is NOT part of sangdb. The face never calls `seal_to_dir` (RESULT.md 11a), so every
// object it acknowledges is lost on restart (11b). This flag is the naive fix, wired HERE in my
// server binary — never in sangdb's code — purely to measure what the fix costs (section 12):
// after every mutating request, pin a snapshot and seal it to `<dir>`.
//
// It is deliberately the *pessimistic* wiring: a synchronous, full-lake seal on every write, on the
// tokio worker thread, immediately after the response is produced. Production would batch. The
// number it yields is therefore an upper bound on the cost, not a typical cost.
//
// `--load <dir>` is the READ half, missing by the same evidence (§12d): the face never calls
// `open`/`load_from_dir` either, so a restarted face serves 404 even over a correctly sealed
// directory. Both flags together are the complete fix, which is what section 13 measures.

use sangdb_face_subset::s3;
use sangdb_face_subset::{Lorelake, Versioned};
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let argv: Vec<String> = std::env::args().collect();
    let addr = argv
        .get(1)
        .filter(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| "127.0.0.1:39478".to_string());
    let flag = |name: &str| argv.iter().position(|a| a == name).map(|i| argv[i + 1].clone());
    let auth = flag("--auth").map(|access_key| s3::S3Auth { access_key, secret: "unused".into() });
    let seal_dir = flag("--seal").map(PathBuf::from);
    let load_dir = flag("--load").map(PathBuf::from);

    // `--load` is the read half of the missing persistence: hydrate the lake from a sealed
    // directory at boot, through sangdb's own `open` ("load if present, else an empty lake. The
    // call a service actually wants at boot"). Without it the face starts empty every time.
    let lake: Versioned<Lorelake> = Versioned::new(match load_dir.clone() {
        Some(dir) => {
            // Timed in-process: the write half's cost is measured at 12b precision, so the read
            // half gets the same treatment. Wall-clock from exec cannot resolve it (see 13b).
            let t0 = std::time::Instant::now();
            let loaded = sangdb_face_subset::open(64, 256, 4096, &dir);
            let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
            match loaded {
            Ok(l) => {
                eprintln!(
                    "[sangdb-s3-server] hydrated {} refs from {} in {:.3}ms",
                    l.list_refs().len(),
                    dir.display(),
                    elapsed
                );
                l
            }
            Err(e) => {
                eprintln!("[sangdb-s3-server] load_from_dir({}) failed: {e}", dir.display());
                Lorelake::new(64, 256, 4096)
            }
            }
        }
        None => Lorelake::new(64, 256, 4096),
    });
    eprintln!(
        "[sangdb-s3-server] sangdb S3 face mounted at / on {addr}{}{}{}",
        if auth.is_some() { " (auth gate)" } else { "" },
        seal_dir
            .as_ref()
            .map(|d| format!(" (sealing to {} after every write)", d.display()))
            .unwrap_or_default(),
        load_dir
            .as_ref()
            .map(|d| format!(" (hydrating from {} at boot)", d.display()))
            .unwrap_or_default()
    );

    let mut router = match auth {
        Some(a) => s3::router_with_auth(lake.clone(), a),
        None => s3::router(lake.clone()),
    };

    if let Some(dir) = seal_dir {
        router = router.layer(move |next: bedrock_http::BoxHandler| {
            let lake = lake.clone();
            let dir = dir.clone();
            Arc::new(move |req: bedrock_http::Request| {
                let next = next.clone();
                let lake = lake.clone();
                let dir = dir.clone();
                Box::pin(async move {
                    let method = req.method();
                    let response = next(req).await;
                    // The naive fix, on every mutation: pin a snapshot (O(1), does not block a
                    // concurrent reader) and synchronously seal that whole snapshot to disk.
                    if matches!(method, bedrock_http::Method::PUT | bedrock_http::Method::DELETE) {
                        let snapshot = lake.pin().await;
                        let started = std::time::Instant::now();
                        let report = sangdb_face_subset::seal_to_dir(&snapshot, &dir);
                        eprintln!(
                            "[seal] {method:?} -> {:?} in {:.1}ms",
                            report.map_err(|e| e.to_string()),
                            started.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    response
                })
            })
        });
    }

    bedrock_http::serve(&addr, router).await?;
    Ok(())
}