use log::LevelFilter;
use env_logger::Builder;

pub fn init() {
    let mut builder = Builder::from_default_env();

    // Set default level to Info if not set
    if std::env::var("RUST_LOG").is_err() {
        builder.filter_level(LevelFilter::Info);
    }

    builder.init();
}
