package dev.rune

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log

/**
 * Connects [RuneActivity] to `rune-notify`'s Android backend (`NotificationManager`).
 *
 * UPSTREAM-DIVERGENCE: Tandem's fork. Upstream's backend is never given an activity, so it can't
 * ask for `POST_NOTIFICATIONS` and notification taps never reach `rune_notify::on_click`.
 *
 * Hands the backend the live activity (Android 13+ permission prompt, `hasWindowFocus`, tap
 * intents aimed at this activity), forwards notification taps carried by the launch intent and by
 * [Activity.onNewIntent], and forwards [Activity.onRequestPermissionsResult]. An activity whose
 * manifest meta-data sets [META_REQUEST_PERMISSION] to `true` asks for the permission when it is
 * created (Android 13+, unless granted or permanently denied).
 *
 * The natives live in `rune-notify`; when the app's library doesn't link it, every call is a no-op.
 */
internal object RuneNotifications {
    /** Activity meta-data: `true` asks for `POST_NOTIFICATIONS` when the activity is created. */
    const val META_REQUEST_PERMISSION: String = "dev.rune.notifications.request_permission"

    private const val TAG: String = "RuneNotifications"
    private const val POST_NOTIFICATIONS: String = "android.permission.POST_NOTIFICATIONS"

    /** `NO_RESULT` in `rune-notify`'s `host_jni.rs`: no answer for `POST_NOTIFICATIONS`. */
    private const val NO_RESULT: Int = Int.MIN_VALUE

    @Volatile
    private var linked: Boolean = true

    /** From `onCreate`, after the native library is loaded; [launchIntent] is null when recreated. */
    fun attach(activity: Activity, launchIntent: Intent?) {
        if (!call { nativeAttach(activity, launchIntent) }) return
        if (Build.VERSION.SDK_INT >= 33 && wantsPermissionPrompt(activity)) {
            call { nativeRequestPermission() }
        }
    }

    /** From `onNewIntent`: a tap on a notification while the activity exists. */
    fun handleIntent(intent: Intent?) {
        if (intent != null) {
            call { nativeHandleIntent(intent) }
        }
    }

    /** From `onRequestPermissionsResult`; returns whether the request was `rune-notify`'s. */
    fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ): Boolean {
        val index = permissions.indexOf(POST_NOTIFICATIONS)
        val result = if (index in grantResults.indices) grantResults[index] else NO_RESULT
        var handled = false
        call { handled = nativePermissionsResult(requestCode, result) }
        return handled
    }

    /** From `onDestroy` when the activity finishes (not for a configuration change). */
    fun detach(activity: Activity) {
        call { nativeDetach(activity) }
    }

    private fun wantsPermissionPrompt(activity: Activity): Boolean {
        return try {
            @Suppress("DEPRECATION")
            val info = activity.packageManager.getActivityInfo(
                activity.componentName,
                PackageManager.GET_META_DATA,
            )
            info.metaData?.getBoolean(META_REQUEST_PERMISSION, false) == true
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }
    }

    private inline fun call(block: () -> Unit): Boolean {
        if (!linked) return false
        return try {
            block()
            true
        } catch (_: UnsatisfiedLinkError) {
            linked = false
            Log.i(TAG, "rune-notify is not linked; system notifications stay off")
            false
        }
    }

    @JvmStatic
    private external fun nativeAttach(activity: Activity, intent: Intent?)

    @JvmStatic
    private external fun nativeHandleIntent(intent: Intent)

    @JvmStatic
    private external fun nativeRequestPermission()

    @JvmStatic
    private external fun nativePermissionsResult(requestCode: Int, result: Int): Boolean

    @JvmStatic
    private external fun nativeDetach(activity: Activity)
}
