// build.rs — compile the song Transformer static library when PII_NER_BACKEND=song is enabled.
//
// The C source is a static artifact committed to `csrc/song/` (emitted once by `song emit --lib`
// from the companion song repo; no runtime dependency on song or Lean). This build script is only
// active when the `song-ner` feature is enabled; with the default feature set it is a no-op.
//
// Compile flags match what song's own `runFwdSub` uses for the CPU substrate:
//   gcc -Ofast -march=native -funroll-loops -pthread

fn main() {
    #[cfg(feature = "song-ner")]
    compile_song_fwd();

    // Tell Cargo to re-run this script if the C source or header change.
    println!("cargo:rerun-if-changed=csrc/song/qfwd_lib.c");
    println!("cargo:rerun-if-changed=csrc/song/qfwd.h");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PII_NER_BACKEND");
}

#[cfg(feature = "song-ner")]
fn compile_song_fwd() {
    cc::Build::new()
        .file("csrc/song/qfwd_lib.c")
        .flag("-Ofast")
        .flag("-march=native")
        .flag("-funroll-loops")
        .flag("-pthread")
        .compile("song_fwd");
    println!("cargo:rustc-link-lib=static=song_fwd");
    println!("cargo:rustc-link-lib=m");
}
