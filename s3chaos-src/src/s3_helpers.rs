// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Antithesis Operations LLC
// Lifted from https://github.com/antithesishq/S3-Compatible-Workload commit 3629c3527b0e
// upstream path: workload/src/s3_helpers.rs
// See THIRD-PARTY-NOTICES.md for the full audit trail.

// LOCAL PATCH (2026-10-01): upstream's `S3Helper::default()` collides with the
// `Default` trait. Newer clippy flags it. Suppress locally; see NOTICES for
// the audit trail.
#![allow(clippy::should_implement_trait)]

// use anyhow::anyhow;
// use anyhow::Ok;
// use anyhow::Result;
use aws_config::BehaviorVersion;
use aws_sdk_s3::{
    config::{Builder, Region},
    error::SdkError,
    primitives::ByteStream,
    Client,
};
// use aws_sdk_s3::{operation::put_object::{PutObjectError, PutObjectOutput}}; // Support put workflow
use aws_sdk_s3::operation::create_bucket::CreateBucketError;
// use aws_sdk_s3::{operation::delete_object::{DeleteObjectError, DeleteObjectOutput}};
// use aws_sdk_s3::config::timeout::TimeoutConfig;
use std::time::Duration;

pub enum S3Result {
    Success,
    Fail,
    Unknown,
}

#[derive(Clone, Default)]
pub struct S3Helper {
    pub endpoint: &'static str,
    pub region: &'static str,
    pub access_key: &'static str,
    pub secret_key: &'static str,
    pub client: Option<Client>,
}

impl S3Helper {
    // LOCAL PATCH (Rivet fork task s3): upstream hardcodes the compose-network endpoint
    // `http://minio:9000` and the `minioadmin` credentials. Outside that compose network
    // (this box runs the control on 127.0.0.1:PORT), the endpoint and credentials are read
    // from the environment with upstream's values as the defaults. Nothing else changes:
    // region, path-style, static credentials and force_path_style(true) are upstream's.
    pub fn default() -> Self {
        let env_or = |k: &str, d: &'static str| -> &'static str {
            match std::env::var(k) {
                Ok(v) => Box::leak(v.into_boxed_str()),
                Err(_) => d,
            }
        };
        Self {
            endpoint: env_or("S3_ENDPOINT", "http://minio:9000"),
            region: env_or("S3_REGION", "us-east-1"),
            access_key: env_or("S3_ACCESS_KEY", "minioadmin"),
            secret_key: env_or("S3_SECRET_KEY", "minioadmin"),
            client: None,
        }
    }

    /*
        NOTES:
            I am intentionally not wrapping the config creation in a retry_async
            This means sometimes creation will fail and puts, gets, deletes will be tried on a connection that does not exist

        INVESTIGATE:
                We configure the SDK, I wonder if minio and R2 work with the latest behavior versions
                Why not randomise some of the defaults e.g.
                    - random operation timeout
                    - random operation attempt timeout
                    - etc. https://docs.aws.amazon.com/sdk-for-rust/latest/dg/timeouts.html

                Other than timeouts, there maybe other configs we want to explore
                https://docs.aws.amazon.com/sdk-for-rust/latest/dg/configure.html

    */
    pub async fn init_client(&mut self) {
        // LOCAL PATCH (2026-10-01): upstream pinned BehaviorVersion::v2025_08_07 which is
        // now deprecated in favor of v2026_01_12. We keep the upstream value to preserve
        // byte-for-byte replay behaviour of the lifted workload; the deprecation warning
        // is suppressed locally rather than edited in upstream's intent.
        #[allow(deprecated)]
        let region = Region::new(self.region);
        #[allow(deprecated)]
        let defaults = aws_config::defaults(BehaviorVersion::v2025_08_07())
            // .timeout_config(
            //     TimeoutConfig::builder()
            //         .operation_timeout(Duration::from_secs(5))
            //         .operation_attempt_timeout(Duration::from_millis(1500))
            //         .build()
            // )
            .load()
            .await;

        let conf = Builder::from(&defaults)
            .credentials_provider(aws_sdk_s3::config::Credentials::new(
                self.access_key,
                self.secret_key,
                None,
                None,
                "static",
            ))
            .region(region)
            .endpoint_url(self.endpoint)
            .force_path_style(true)
            .build();

        self.client = Some(Client::from_conf(conf));
    }

    /*
        INVESTIGATE:
            There is such a thing as enabling bucket versioning -- prior to enabling, buckets have the "null" version (null we always stay null)
            After you version-enable a bucket, it can never return to an unversioned state
            But you can suspend versioning on that bucket.

            https://docs.aws.amazon.com/AmazonS3/latest/userguide/Versioning.html

            once enabled:
                PUT -> creates a new version; the previous current becomes noncurrent.
                    -> if you suspend new puts get the "null" version i.e no new version ID


                DELETE(no version_id specified)
                    -> creates a delete marker (object appears deleted in normal GET/HEAD).
                    -> data still exists underneath; you can delete the marker to restore.
                (note: Unversioned: object data is removed.)

                DELETE (with version_id)
                    -> removes exactly that version.
                    -> in Enabled/Suspended, other versions remain

                GET/HEAD
                    -> by default returns the current version (or 404 if a delete marker is current).
                    -> you can specify version_id to read older versions (only in Enabled/Suspended).
    */
    pub async fn ensure_bucket(&self, bucket: &str) -> anyhow::Result<()> {
        // idempotent-ish create
        let s3 = self.client.as_ref().unwrap();
        let s = format!("bucket: {bucket}, list buckets");
        let bucket_exists = retry_async(&s, 2, || async { s3.list_buckets().send().await })
            .await?
            .buckets()
            .iter()
            .any(|b| b.name().unwrap_or("") == bucket);
        if bucket_exists {
            return Ok(());
        }
        let s = format!("bucket: {bucket}, create bucket");
        match retry_async(&s, 2, || async {
            s3.create_bucket().bucket(bucket).send().await
        })
        .await
        {
            Ok(_) => Ok(()),
            Err(e) => {
                // If race or already exists, ignore; else bubble up
                if is_bucket_already_owned(&e) {
                    Ok(())
                } else {
                    Err(e.into())
                }
            }
        }
    }

    pub async fn get_data(&self, bucket: &str, key: &str) -> anyhow::Result<Vec<u8>> {
        let resp = self
            .client
            .as_ref()
            .unwrap()
            .get_object()
            .bucket(bucket)
            .key(key)
            .send()
            .await?;
        // Collect the streaming body into a single buffer:
        let bytes: Vec<u8> = resp.body.collect().await?.to_vec();
        Ok(bytes)
    }

    /*
        TODO:
            - Check all variants of PutObjectError and make sure its handled properly
            I.e. if the Put explicitly fails, no need to retry
            however for ambigious errors we should definitely retry

        NOTES:
            When container stop happens, we expect to get this kind of error
            attempt: 0/2, failed: DispatchFailure(DispatchFailure { source: ConnectorError { kind: Io, source: hyper_util::client::legacy::Error(Connect, ConnectError("dns error", Custom { kind: Uncategorized, error: "failed to lookup address information: Name or service not known" })), connection: Unknown } })

            When container pause happens, we don't get any error messages
            It looks like it defaults to using AWS SDK's default strategy defined by the TimeoutConfig in the config builder
            The default strategy seems to be infinite retries
    */
    pub async fn single_write(&self, bucket: &str, key: &str, data: Vec<u8>) -> S3Result {
        let s = format!("key: {key}, single put");
        match retry_async(&s, 2, || async {
            self.client
                .as_ref()
                .unwrap()
                .put_object()
                .bucket(bucket)
                .key(key)
                .body(ByteStream::from(data.clone()))
                .send()
                .await
        })
        .await
        {
            Ok(v) => {
                println!("INFO: key: {key}, success {:?}", v);
                S3Result::Success
            }
            Err(e) => handle_errors(&e),
        }
    }

    /*
       NOTES:
           S3 requires parts >= 5 MiB except the last; MinIO enforces same by default.

       INVESTIGATE:
           I wonder if there is a way in R2 or S3 to set this lower for miniturization
           (probably not needed since 5MiB sounds pretty small anyways)

       TESTING SCENARIOS:
           Interesting scenarios we could mention:
               1. What if we purposely shuffle the order of multipart_write (fault injector already kind of does this)?
               2. What if parts come from different workloads?
               3. Low number of keys maybe interesting -- more likely to collide
           https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html#distributedmpupload
    */
    pub async fn multipart_write(
        &self,
        bucket: &str,
        key: &str,
        parts_data: Vec<Vec<u8>>,
    ) -> S3Result {
        // println!("S3: starting multipart write");
        let s3 = self.client.as_ref().unwrap();
        let s = format!("key: {key}, initialize multi-part put");
        let init = match retry_async(&s, 2, || async {
            s3.create_multipart_upload()
                .bucket(bucket)
                .key(key)
                .send()
                .await
        })
        .await
        {
            Ok(v) => v,
            Err(e) => return handle_errors(&e),
        };

        let upload_id = init.upload_id().expect("unreachable: missing upload id"); // Will Panic

        let mut etags = Vec::new();
        for (idx, data) in parts_data.into_iter().enumerate() {
            let s = format!("key: {key}, sending part {}", idx + 1);
            let resp = match retry_async(&s, 2, || async {
                s3.upload_part()
                    .bucket(bucket)
                    .key(key)
                    .upload_id(upload_id)
                    .part_number((idx + 1) as i32)
                    .body(ByteStream::from(data.clone()))
                    .send()
                    .await
            })
            .await
            {
                Ok(v) => v,
                Err(e) => return handle_errors(&e),
            };

            etags.push(
                aws_sdk_s3::types::CompletedPart::builder()
                    .part_number((idx + 1) as i32)
                    .e_tag(resp.e_tag().unwrap_or(""))
                    .build(),
            );

            // NOTE: small pacing to be not spammy, wonder if this is needed
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        let completed = aws_sdk_s3::types::CompletedMultipartUpload::builder()
            .set_parts(Some(etags))
            .build();

        let s = format!("key: {key}, completion signal for multi-part put");
        match retry_async(&s, 2, || async {
            s3.complete_multipart_upload()
                .bucket(bucket)
                .key(key)
                .upload_id(upload_id)
                .multipart_upload(completed.clone())
                .send()
                .await
        })
        .await
        {
            Ok(v) => {
                println!("INFO: key: {key}, success {:?}", v);
                S3Result::Success
            }
            Err(e) => handle_errors(&e),
        }
    }

    pub async fn delete_object(&self, bucket: &str, key: &str) -> S3Result {
        // If you try to delete something that does not exist you will get a: 204 No Content -->
        // which is a success
        let s = format!("key: {key}, delete");
        match retry_async(&s, 2, async || {
            self.client
                .as_ref()
                .unwrap()
                .delete_object()
                .bucket(bucket)
                .key(key)
                .send()
                .await
        })
        .await
        {
            Ok(v) => {
                println!("INFO: key: {key}, success {:?}", v);
                S3Result::Success
            }
            Err(e) => handle_errors(&e),
        }
    }
}

// error handling
fn is_bucket_already_owned(e: &SdkError<CreateBucketError>) -> bool {
    let msg = e.to_string();
    msg.contains("BucketAlreadyOwnedByYou") || msg.contains("BucketAlreadyExists")
}

/*
 Use handle_errors inside retry_async because we don't want to retry explicit fails
*/
async fn retry_async<F, Fut, T, E>(action: &str, retries: usize, mut f: F) -> Result<T, E>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
    E: std::fmt::Debug,
{
    let mut err = None;

    for i in 1..=retries {
        match f().await {
            Ok(v) => return Ok(v),
            Err(e) => {
                println!(
                    "INFO: attempt: {i}/{retries}, action: {action}, failed: {:?}",
                    e
                );
                tokio::time::sleep(Duration::from_millis(30000)).await;
                err = Some(e);
            }
        }
    }

    match err {
        Some(e) => Err(e),
        None => panic!("unreachable"),
    }
}

fn handle_errors<E, R>(err: &SdkError<E, R>) -> S3Result
where
    E: std::fmt::Debug,
    R: std::fmt::Debug,
{
    match err {
        SdkError::TimeoutError(e) => {
            // Unknown outcome: request may have succeeded
            println!("ERR: timeout err: {:?}", e);
            S3Result::Unknown
        }
        SdkError::DispatchFailure(df) => {
            // Unknown outcome: Transport-level; most likely a timeout
            // TODO: but we should check the inner chain for timeouts just in case
            println!("ERR: dispatch err: {:?}", df);
            S3Result::Unknown
        }
        SdkError::ServiceError(se) => {
            // Known outcome: server replied and op did not succeed
            println!("ERR: service err: {:?}", se);
            S3Result::Fail
        }
        SdkError::ResponseError(re) => {
            // Known outcome: server replied and op did not succeed
            println!("ERR: response err: {:?}", re);
            S3Result::Fail
        }
        SdkError::ConstructionFailure(cf) => {
            // Known outcome: Local/config error
            println!("ERR: construction err: {:?}", cf);
            S3Result::Fail
        }
        e => {
            println!("FAIL: unreachable {:?}", e);
            S3Result::Unknown
        }
    }
}
