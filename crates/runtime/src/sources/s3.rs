use super::http;
use crate::{
    ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit,
    model::digest_json, plugins::read_line, state::RECORD_LIMIT,
};
use async_trait::async_trait;
use futures_util::TryStreamExt;
use object_store::{
    GetOptions, ObjectMeta, ObjectStore,
    aws::{AmazonS3, AmazonS3Builder},
    path::Path,
};
use reqwest::Url;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, net::IpAddr};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufReader};

const MAX_OBJECT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    bucket: String,
    prefix: String,
    endpoint: Option<String>,
    region: Option<String>,
    access_key_id: String,
    secret_access_key: String,
    session_token: Option<String>,
}

struct S3Jsonl {
    store: AmazonS3,
    prefix: Path,
    bucket: String,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let prefix =
        Path::parse(&options.prefix).map_err(|_| Error::config("Invalid S3 Source prefix"))?;
    let mut builder = AmazonS3Builder::new()
        .with_bucket_name(&options.bucket)
        .with_access_key_id(crate::config::resolve_secret(&options.access_key_id)?)
        .with_secret_access_key(crate::config::resolve_secret(&options.secret_access_key)?);
    if let Some(region) = options.region {
        builder = builder.with_region(region);
    }
    if let Some(reference) = options.session_token {
        builder = builder.with_token(crate::config::resolve_secret(&reference)?);
    }
    if let Some(endpoint) = options.endpoint {
        let url = Url::parse(&endpoint).map_err(|_| Error::config("Invalid S3 Source endpoint"))?;
        let allow_http = url.scheme() == "http"
            && url.host_str().is_some_and(|host| {
                host == "localhost"
                    || host
                        .trim_matches(['[', ']'])
                        .parse::<IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            });
        if !(url.scheme() == "https" || allow_http)
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.query().is_some()
        {
            return Err(Error::config(
                "S3 Source requires an HTTPS endpoint or local HTTP endpoint",
            ));
        }
        builder = builder.with_endpoint(endpoint).with_allow_http(allow_http);
    }
    let store = builder
        .build()
        .map_err(|_| Error::config("Invalid S3 Source configuration"))?;
    Ok(Box::new(S3Jsonl {
        store,
        prefix,
        bucket: options.bucket,
    }))
}

fn store_error(error: object_store::Error) -> Error {
    match error {
        object_store::Error::Unauthenticated { .. }
        | object_store::Error::PermissionDenied { .. } => {
            Error::new("s3_access", "S3 access denied")
        }
        object_store::Error::NotFound { .. } | object_store::Error::Precondition { .. } => {
            Error::new("s3_object", "S3 object changed or no longer exists")
        }
        _ => http::unavailable(),
    }
}

fn object_error(_: std::io::Error) -> Error {
    Error::new("s3_object", "Could not spool or read an S3 object")
}

#[async_trait]
impl Source for S3Jsonl {
    fn finite(&self) -> bool {
        true
    }

    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        tokio::select! {
            _ = context.cancellation().cancelled() => Ok(SourceExit::Stopped),
            result = self.scan(context) => result.map(|()| SourceExit::Finished),
        }
    }
}

impl S3Jsonl {
    async fn scan(&self, context: &SourceContext) -> Result<()> {
        let mut objects = self.store.list(Some(&self.prefix));
        // The S3 library wraps HTTP authorization and transport failures from ListObjectsV2 together.
        while let Some(object) = objects.try_next().await.map_err(|_| {
            Error::new(
                "s3_list",
                "Could not list S3 objects. Check endpoint and list permission",
            )
        })? {
            if object.location.as_ref().ends_with(".jsonl") {
                context.wait_for_capacity().await?;
                self.ingest(object, context).await?;
            }
        }
        context.report(None)
    }

    async fn ingest(&self, object: ObjectMeta, context: &SourceContext) -> Result<()> {
        if object.size > MAX_OBJECT_BYTES {
            return Err(Error::new("s3_object", "S3 JSONL object exceeds 64 MiB"));
        }
        let response = self
            .store
            .get_opts(
                &object.location,
                GetOptions {
                    if_match: object.e_tag,
                    version: object.version,
                    ..GetOptions::default()
                },
            )
            .await
            .map_err(store_error)?;
        let version = response.meta.version.clone();
        let mut chunks = response.into_stream();
        let mut snapshot = tokio::fs::File::from_std(tempfile::tempfile().map_err(object_error)?);
        let mut digest = Sha256::new();
        let mut count = 0_u64;
        while let Some(chunk) = chunks.try_next().await.map_err(store_error)? {
            count += chunk.len() as u64;
            if count > MAX_OBJECT_BYTES {
                return Err(Error::new("s3_object", "S3 JSONL object exceeds 64 MiB"));
            }
            snapshot.write_all(&chunk).await.map_err(object_error)?;
            digest.update(&chunk);
        }
        if count != object.size {
            return Err(Error::new(
                "s3_object",
                "S3 object size changed during download",
            ));
        }
        let version = version.unwrap_or_else(|| format!("{:x}", digest.finalize()));
        let key = object.location.as_ref();
        let identity = digest_json(&(&self.bucket, key, &version));
        snapshot.rewind().await.map_err(object_error)?;
        let mut reader = BufReader::new(snapshot);
        let mut line = 0_u64;
        while let Some(frame) = read_line(&mut reader, RECORD_LIMIT)
            .await
            .map_err(object_error)?
        {
            line += 1;
            let payload = serde_json::from_slice(&frame).map_err(|_| {
                Error::new(
                    "invalid_jsonl",
                    "S3 object contains an invalid JSONL record",
                )
            })?;
            context
                .accept(
                    InputRecord {
                        external_id: format!("{identity}:{line}"),
                        kind: Kind::Snapshot,
                        data_type: "s3.jsonl.v1".into(),
                        occurred_at: None,
                        payload,
                        attributes: BTreeMap::from([
                            ("bucket".into(), json!(self.bucket)),
                            ("key".into(), json!(key)),
                            ("version".into(), json!(version)),
                            ("line".into(), json!(line)),
                        ]),
                    },
                    None,
                )
                .await?;
        }
        Ok(())
    }
}
