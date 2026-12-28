//! Idempotent Android logcat tracing and rustls crypto provider initialization.

use std::sync::Once;

static ANDROID_DEVICE_INIT: Once = Once::new();

pub fn init_android_logging_and_tls(log_tag: &'static str) {
    ANDROID_DEVICE_INIT.call_once(|| {
        http_client::ensure_rustls_crypto_provider();

        if let Ok(layer) = tracing_android::layer(log_tag) {
            use tracing_subscriber::layer::SubscriberExt;
            use tracing_subscriber::util::SubscriberInitExt;
            let _ = tracing_subscriber::registry().with(layer).try_init();
        }
    });
}
