//! JNI entry points for `dev.rune.RuneNotifications`, which `dev.rune.RuneActivity` calls so this
//! backend gets the live activity (permission prompt, `hasWindowFocus`, tap intents aimed at it),
//! sees notification taps in launch and new intents, and hears permission results.
//!
//! UPSTREAM-DIVERGENCE: Tandem's fork. Upstream ships this backend, but no host calls [`init`],
//! [`handle_intent`] or [`on_request_permissions_result`], so a `RuneActivity` app can't ask for
//! `POST_NOTIFICATIONS` and a tap never reaches `on_click`. The symbols are looked up by name
//! (`Java_dev_rune_RuneNotifications_*`), so an app that doesn't link `rune-notify` only gets an
//! `UnsatisfiedLinkError`, which the Kotlin side swallows.

#![allow(unsafe_code)]

use std::ptr;

use jni_sys::{JNI_FALSE, JNI_OK, JNI_TRUE, JNIEnv, JavaVM, jboolean, jclass, jint, jobject};

use super::{handle_intent, host_refs, init, lock, on_request_permissions_result, set_activity};
use crate::android_format::POST_NOTIFICATIONS_PERMISSION;

/// `RuneNotifications.NO_RESULT`: the result carried no answer for `POST_NOTIFICATIONS` (an
/// interrupted request with empty arrays).
const NO_RESULT: jint = jint::MIN;

/// The process's `JavaVM*` from a native method's `JNIEnv*`.
///
/// # Safety
/// `env` must be the calling thread's valid `JNIEnv*`.
unsafe fn java_vm(env: *mut JNIEnv) -> Option<*mut JavaVM> {
    let mut vm: *mut JavaVM = ptr::null_mut();
    // SAFETY: caller guarantees `env` is valid; `GetJavaVM` writes the process `JavaVM*`.
    let rc = unsafe { ((**env).GetJavaVM?)(env, &mut vm) };
    (rc == JNI_OK && !vm.is_null()).then_some(vm)
}

/// `RuneNotifications.nativeAttach(Activity, Intent?)`: from `Activity.onCreate`, with the launch
/// intent unless the activity was recreated from saved state.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_rune_RuneNotifications_nativeAttach(
    env: *mut JNIEnv,
    _class: jclass,
    activity: jobject,
    intent: jobject,
) {
    crate::caught("RuneNotifications.nativeAttach", (), || {
        // SAFETY: ART passes the UI thread's `JNIEnv*` and live local references.
        let Some(vm) = (unsafe { java_vm(env) }) else { return };
        // SAFETY: `vm` is the process `JavaVM*`; `activity` is a live `android.app.Activity`
        // and `intent` is null or a live `android.content.Intent`, both on this thread.
        unsafe {
            init(vm.cast(), activity.cast());
            if !intent.is_null() {
                handle_intent(intent.cast(), false);
            }
        }
    });
}

/// `RuneNotifications.nativeHandleIntent(Intent)`: from `Activity.onNewIntent`.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_rune_RuneNotifications_nativeHandleIntent(
    _env: *mut JNIEnv,
    _class: jclass,
    intent: jobject,
) {
    crate::caught("RuneNotifications.nativeHandleIntent", (), || {
        // SAFETY: `intent` is null or a live `android.content.Intent` on this thread.
        unsafe { handle_intent(intent.cast(), false) };
    });
}

/// `RuneNotifications.nativeRequestPermission()`: asks for `POST_NOTIFICATIONS` on Android 13+
/// unless it is granted or was permanently denied.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_rune_RuneNotifications_nativeRequestPermission(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    crate::caught("RuneNotifications.nativeRequestPermission", (), || {
        crate::request_permission(|_| {});
    });
}

/// `RuneNotifications.nativePermissionsResult(Int, Int): Boolean`: from
/// `Activity.onRequestPermissionsResult`, with `POST_NOTIFICATIONS`'s grant result or
/// [`NO_RESULT`]. Returns whether the request was this backend's.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_rune_RuneNotifications_nativePermissionsResult(
    _env: *mut JNIEnv,
    _class: jclass,
    request_code: jint,
    result: jint,
) -> jboolean {
    let handled = crate::caught("RuneNotifications.nativePermissionsResult", false, || {
        if result == NO_RESULT {
            on_request_permissions_result(request_code, &[], &[])
        } else {
            on_request_permissions_result(request_code, &[POST_NOTIFICATIONS_PERMISSION], &[result])
        }
    });
    if handled { JNI_TRUE } else { JNI_FALSE }
}

/// `RuneNotifications.nativeDetach(Activity)`: from `Activity.onDestroy` (not for a configuration
/// change); forgets the activity if it is the one attached.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_rune_RuneNotifications_nativeDetach(
    env: *mut JNIEnv,
    _class: jclass,
    activity: jobject,
) {
    crate::caught("RuneNotifications.nativeDetach", (), || {
        let attached = {
            let guard = lock(host_refs());
            !guard.activity.is_null()
                // SAFETY: `env` is this thread's `JNIEnv*`; `guard.activity` is a live global
                // reference while locked and `activity` a live local reference.
                && unsafe {
                    (**env).IsSameObject.is_some_and(|same| same(env, guard.activity, activity) == JNI_TRUE)
                }
        };
        if attached {
            // SAFETY: null clears the attached activity.
            unsafe { set_activity(ptr::null_mut()) };
        }
    });
}
