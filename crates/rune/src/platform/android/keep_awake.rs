//! Tandem-owned (not in upstream Rune): the Android backend of [`crate::KeepAwakeGuard::system`].
//!
//! On Android, keeping the system working means keeping the process alive: Android freezes or
//! kills an app about a minute after it leaves the screen. Holds are counted process-wide here;
//! the first one taken and the last one released are passed to `dev.rune.RuneKeepAwake.setHeld`,
//! which runs the app's own foreground service (named in its manifest) while a hold is taken and
//! no activity of the app is in front. An app that declares no such service gets
//! [`crate::KeepAwakeError::Unsupported`], as before.

#![cfg_attr(target_os = "android", allow(unsafe_code))]

#[cfg(test)]
#[path = "keep_awake_tests.rs"]
mod tests;

/// The process-wide count of system holds. [`Holds::take`] and [`Holds::give`] return the value
/// to pass to the Kotlin side when the count crosses zero.
#[derive(Debug, Default)]
pub(crate) struct Holds {
    count: usize,
}

impl Holds {
    /// One more hold; `Some(true)` when it is the first.
    pub(crate) fn take(&mut self) -> Option<bool> {
        self.count += 1;
        (self.count == 1).then_some(true)
    }

    /// One hold fewer; `Some(false)` when it was the last. A release without a hold is ignored.
    pub(crate) fn give(&mut self) -> Option<bool> {
        if self.count == 0 {
            return None;
        }
        self.count -= 1;
        (self.count == 0).then_some(false)
    }
}

#[cfg(target_os = "android")]
pub(crate) use imp::{AndroidHold, acquire, init};

#[cfg(target_os = "android")]
mod imp {
    use std::sync::{Mutex, OnceLock};

    use jni_sys::{JNIEnv, jclass, jmethodID, jvalue};

    use super::Holds;
    use crate::platform::android::bridge::{LocalRef, jni_clear_exception, jni_delete_global_ref, with_jni_env};

    struct Bridge {
        class: jclass,
        set_held: jmethodID,
    }

    // SAFETY: a JNI global class reference and a static `jmethodID` are valid on every thread for
    // the life of the ART process.
    unsafe impl Send for Bridge {}
    // SAFETY: as above; they are only read after `init`.
    unsafe impl Sync for Bridge {}

    static BRIDGE: OnceLock<Bridge> = OnceLock::new();
    static HOLDS: Mutex<Holds> = Mutex::new(Holds { count: 0 });

    /// From `JNI_OnLoad` (the app's class loader is in reach there): finds
    /// `dev.rune.RuneKeepAwake.setHeld(Z)Z`. A host without the class keeps keep-awake unsupported.
    ///
    /// # Safety
    /// `env` must be a valid `JNIEnv*` for the calling thread.
    pub(crate) unsafe fn init(env: *mut JNIEnv) {
        if BRIDGE.get().is_some() {
            return;
        }
        // SAFETY: `env` is valid per the caller; local refs are owned by `LocalRef`, exceptions
        // are cleared before returning.
        unsafe {
            let (Some(find_class), Some(get_static), Some(new_global)) =
                ((**env).FindClass, (**env).GetStaticMethodID, (**env).NewGlobalRef)
            else {
                return;
            };
            let cls = LocalRef::adopt(env, find_class(env, c"dev/rune/RuneKeepAwake".as_ptr()));
            if jni_clear_exception(env) || cls.obj().is_null() {
                return;
            }
            let set_held = get_static(env, cls.obj(), c"setHeld".as_ptr(), c"(Z)Z".as_ptr());
            if jni_clear_exception(env) || set_held.is_null() {
                return;
            }
            let class = new_global(env, cls.obj());
            if jni_clear_exception(env) || class.is_null() {
                return;
            }
            if let Err(unused) = BRIDGE.set(Bridge { class, set_held }) {
                jni_delete_global_ref(env, unused.class);
            }
        }
    }

    /// Calls `RuneKeepAwake.setHeld(held)`; true when the app declares a keep-alive service.
    fn set_held(held: bool) -> bool {
        let Some(bridge) = BRIDGE.get() else { return false };
        with_jni_env(|env| {
            // SAFETY: `env` is attached to this thread; `bridge` holds a live global class ref and
            // the matching static method id.
            unsafe {
                let Some(call) = (**env).CallStaticBooleanMethodA else { return false };
                let arg = jvalue { z: u8::from(held) };
                let ok = call(env, bridge.class, bridge.set_held, &arg);
                !jni_clear_exception(env) && ok != 0
            }
        })
        .unwrap_or(false)
    }

    /// One system hold, released on drop.
    #[derive(Debug)]
    pub(crate) struct AndroidHold(());

    impl Drop for AndroidHold {
        fn drop(&mut self) {
            let crossed = HOLDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).give();
            if let Some(held) = crossed {
                set_held(held);
            }
        }
    }

    /// Takes a system hold. Fails when the app declares no keep-alive service.
    pub(crate) fn acquire() -> Result<AndroidHold, String> {
        if BRIDGE.get().is_none() {
            return Err("the Android host has no dev.rune.RuneKeepAwake".to_owned());
        }
        let mut holds = HOLDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(held) = holds.take()
            && !set_held(held)
        {
            holds.give();
            return Err("the app declares no foreground service (<application> meta-data dev.rune.keep_awake_service)".to_owned());
        }
        Ok(AndroidHold(()))
    }
}
