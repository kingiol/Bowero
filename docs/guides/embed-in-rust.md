# 在独立 Rust 应用中嵌入 Bowero

使用 `bowero-runtime` 将 Pipeline 嵌入应用进程。以下步骤使用本地离线样例，需要 Git、Rust 1.89+、Cargo 和 C 工具链。用 `sqlite3` 检查结果。

## 添加 Runtime 依赖

从 Bowero 仓库根目录打包 Runtime，创建一个独立应用并复制离线样例。

```bash
cargo package --locked -p bowero-runtime
app_dir="$(mktemp -d)/bowero-embedded-demo"
cargo new --vcs none "$app_dir"
tar -xzf target/package/bowero-runtime-0.1.0.crate -C "$app_dir"
cp examples/offline/pipeline.yaml examples/offline/input.jsonl "$app_dir/"
cd "$app_dir"
```

将应用的 `Cargo.toml` 中空的 `[dependencies]` 段替换为以下内容。

```toml
[dependencies]
bowero-runtime = { path = "./bowero-runtime-0.1.0" }
tokio = { version = "1", features = ["macros", "rt-multi-thread", "signal"] }
```

## 运行 Pipeline

将以下内容保存为 `src/main.rs`，然后在应用目录运行 `cargo run`。

```rust
use bowero_runtime::{LoadedPipeline, Registry, Runtime};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pipeline = LoadedPipeline::load("pipeline.yaml", Registry::default())?;
    let runtime = Runtime::open(pipeline, ".state")?;
    runtime.start(false).await?;
    tokio::select! {
        result = runtime.wait() => result?,
        signal = tokio::signal::ctrl_c() => {
            signal?;
            runtime.shutdown().await?;
        }
    }
    Ok(())
}
```

在另一个终端进入同一个应用目录，检查 SQLite 输出。预期结果为 `3`。

```bash
sqlite3 output/activity.db 'SELECT count(*) FROM records;'
```

按 Ctrl+C 等待 Runtime 停止，再运行 `cargo run`。保留同一 `.state` 目录，重启后计数仍为 `3`。

[离线样例](../../examples/offline/) · [仓库内的 Embedded 示例](../../crates/runtime/examples/embedded.rs) · [运行时规格](../reference/runtime-spec.md)
