use async_trait::async_trait;
use bowero_runtime::{
    DataRecord, Error, InputRecord, Kind, LoadedPipeline, Processor, Registry, Result, Runtime,
    Sink, SinkFailure, Source, SourceContext, SourceExit,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs,
    sync::{Arc, Mutex},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NumberSource {
    values: Vec<i64>,
}

#[async_trait]
impl Source for NumberSource {
    fn finite(&self) -> bool {
        true
    }

    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        let cursor: usize = match context.cursor()? {
            Some(value) => serde_json::from_value(value)
                .map_err(|_| Error::new("invalid_cursor", "Expected an integer cursor"))?,
            None => 0,
        };
        for (index, value) in self.values.iter().enumerate().skip(cursor) {
            context
                .accept(
                    InputRecord {
                        external_id: index.to_string(),
                        kind: Kind::Snapshot,
                        data_type: "example.number.v1".into(),
                        occurred_at: None,
                        payload: json!(value),
                        attributes: Default::default(),
                    },
                    Some(&json!(index + 1)),
                )
                .await?;
        }
        Ok(SourceExit::Finished)
    }
}

struct DoublePositive;

impl Processor for DoublePositive {
    fn process(&self, mut record: DataRecord) -> Result<Option<DataRecord>> {
        let value = record
            .payload
            .as_i64()
            .ok_or_else(|| Error::new("invalid_payload", "Expected an integer payload"))?;
        if value <= 0 {
            return Ok(None);
        }
        record.payload = json!(value * 2);
        Ok(Some(record))
    }
}

type Deliveries = Arc<Mutex<Vec<(String, DataRecord)>>>;

struct CollectSink(Deliveries);

#[async_trait]
impl Sink for CollectSink {
    async fn write(
        &mut self,
        record: &DataRecord,
        delivery_id: &str,
    ) -> std::result::Result<(), SinkFailure> {
        self.0
            .lock()
            .unwrap()
            .push((delivery_id.to_owned(), record.clone()));
        Ok(())
    }
}

#[tokio::test]
async fn registered_native_plugins_share_delivery_and_resume_state() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("pipeline.yaml");
    let state = directory.path().join("state");
    fs::write(
        &config,
        "version: 1
id: native_plugins
sources:
  first: {type: native_numbers, values: [3, 0]}
  second: {type: native_numbers, values: [5]}
processors:
  - {type: native_double_positive}
sinks:
  custom: {type: native_collect}
  archive: {type: jsonl, path: archive.jsonl}
",
    )
    .unwrap();
    let delivered = Deliveries::default();
    let mut registry = Registry::default();
    registry
        .register_source("native_numbers", |config| {
            Ok(Box::new(config.options::<NumberSource>()?))
        })
        .unwrap();
    registry
        .register_processor("native_double_positive", |_| Ok(Arc::new(DoublePositive)))
        .unwrap();
    let sink_deliveries = delivered.clone();
    registry
        .register_sink("native_collect", move |_| {
            Ok(Box::new(CollectSink(sink_deliveries.clone())))
        })
        .unwrap();

    let pipeline = LoadedPipeline::load(&config, registry).unwrap();
    for _ in 0..2 {
        let runtime = Runtime::open(pipeline.clone(), &state).unwrap();
        runtime.start(true).await.unwrap();
        runtime.wait().await.unwrap();
        let status = runtime.status().unwrap();
        assert_eq!(status.sources["first"].filtered, 1);
        assert_eq!(status.sources["second"].filtered, 0);
        assert_eq!(status.sinks["archive"].delivered, 2);
        assert_eq!(status.sinks["custom"].delivered, 2);
    }

    let mut delivered = delivered.lock().unwrap();
    delivered.sort_by(|a, b| a.1.source.instance_id.cmp(&b.1.source.instance_id));
    assert_eq!(delivered.len(), 2);
    assert_ne!(delivered[0].0, delivered[1].0);
    assert_ne!(delivered[0].1.id, delivered[1].1.id);
    for ((_, record), (instance, value)) in delivered.iter().zip([("first", 3), ("second", 5)]) {
        assert_eq!(record.source.plugin, "native_numbers");
        assert_eq!(record.source.instance_id, instance);
        assert_eq!(record.source.external_id, "0");
        assert_eq!(record.raw, Some(json!(value)));
        assert_eq!(record.payload, json!(2 * value));
    }
    let archive = fs::read_to_string(directory.path().join("archive.jsonl")).unwrap();
    let mut records: Vec<DataRecord> = archive
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    records.sort_by(|a, b| a.source.instance_id.cmp(&b.source.instance_id));
    assert_eq!(records.len(), delivered.len());
    for (record, (_, captured)) in records.iter().zip(delivered.iter()) {
        assert_eq!(json!(record), json!(captured));
    }
}
