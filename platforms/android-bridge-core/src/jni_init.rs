//! Shared JNI helper for initializing `ndk_context` (required by `cpal`/Oboe)
//! and Android logcat tracing.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;

use jni::JNIEnv;
use jni::objects::JObject;
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean};

static ANDROID_INIT: Mutex<bool> = Mutex::new(false);

pub fn init_android_context(
    env: JNIEnv<'_>,
    app_context: JObject<'_>,
    log_tag: &'static str,
) -> jboolean {
    let res = catch_unwind(AssertUnwindSafe(|| -> anyhow::Result<()> {
        let mut initialized = ANDROID_INIT
            .lock()
            .map_err(|_| anyhow::anyhow!("ANDROID_INIT lock poisoned"))?;
        if *initialized {
            return Ok(());
        }

        let vm = env
            .get_java_vm()
            .map_err(|e| anyhow::anyhow!("get_java_vm failed: {e}"))?;

        let context_ref = env
            .new_global_ref(app_context)
            .map_err(|e| anyhow::anyhow!("new_global_ref(app_context) failed: {e}"))?;
        let leaked = Box::new(context_ref);
        let ctx_ptr = leaked.as_raw().cast();
        Box::leak(leaked);
        unsafe {
            ndk_context::initialize_android_context(vm.get_java_vm_pointer().cast(), ctx_ptr);
        }

        android_device_core::jni_init::init_android_logging_and_tls(log_tag);
        *initialized = true;

        Ok(())
    }));

    match res {
        Ok(Ok(())) => JNI_TRUE,
        _ => JNI_FALSE,
    }
}
