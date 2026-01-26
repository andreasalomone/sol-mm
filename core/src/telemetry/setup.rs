use tracing_subscriber::{EnvFilter, fmt, prelude::*};
use anyhow::Result;

pub fn init_telemetry() -> Result<()> {
    // Audit Note: Use RUST_LOG env var to control level (default: info)
    let env_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info"));

    // For production, we might want JSON. For CLI, pretty print is better.
    // We can auto-detect or configure this. For now, we use a human-readable format.
    let fmt_layer = fmt::layer()
        .with_target(false)
        .with_thread_ids(true)
        .with_file(false) // Reduce clutter
        .with_line_number(false);

    // Redirect all `log` events to `tracing`
    let _ = tracing_log::LogTracer::init();

    let _ = tracing_subscriber::registry()
        .with(env_filter)
        .with(fmt_layer)
        .try_init();

    Ok(())
}
