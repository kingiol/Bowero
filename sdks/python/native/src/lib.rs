use bowero_embedded::Embedded;
use pyo3::{create_exception, exceptions::PyException, prelude::*};
use std::path::PathBuf;

create_exception!(_bowero_embedded, RuntimeError, PyException);

fn error(error: bowero_runtime::Error) -> PyErr {
    RuntimeError::new_err((error.code, error.message))
}

#[pyclass]
struct NativeRuntime(Embedded);

#[pymethods]
impl NativeRuntime {
    #[new]
    #[pyo3(signature = (config, state_dir, records_sink=None))]
    fn new(
        py: Python<'_>,
        config: PathBuf,
        state_dir: PathBuf,
        records_sink: Option<String>,
    ) -> PyResult<Self> {
        py.detach(move || Embedded::open(&config, &state_dir, records_sink.as_deref()))
            .map(Self)
            .map_err(error)
    }

    fn start(&self, py: Python<'_>, once: bool) -> PyResult<()> {
        py.detach(|| self.0.start(once)).map_err(error)
    }

    fn status(&self, py: Python<'_>) -> PyResult<String> {
        py.detach(|| {
            self.0
                .status()
                .map(|status| serde_json::json!(status).to_string())
        })
        .map_err(error)
    }

    fn stop(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| self.0.stop()).map_err(error)
    }

    fn records(&self, py: Python<'_>, cursor: Option<String>, limit: usize) -> PyResult<String> {
        py.detach(|| {
            self.0
                .records(cursor.as_deref(), limit)
                .map(|page| serde_json::json!(page).to_string())
        })
        .map_err(error)
    }

    fn close(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| self.0.close()).map_err(error)
    }
}

#[pymodule]
fn _bowero_embedded(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<NativeRuntime>()?;
    module.add("RuntimeError", module.py().get_type::<RuntimeError>())?;
    Ok(())
}
