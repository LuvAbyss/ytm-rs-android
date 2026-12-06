//! The Android app's native library: NativeActivity starts the app here.
#![cfg(target_os = "android")]

#[unsafe(no_mangle)]
fn android_main(app: ytm_rs::AndroidApp) {
    ytm_rs::android_main(app);
}
