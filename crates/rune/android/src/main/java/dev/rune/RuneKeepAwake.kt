package dev.rune

import android.app.Activity
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log

/**
 * Android backend of `KeepAwakeGuard::system` (`crates/rune/src/platform/android/keep_awake.rs`).
 *
 * UPSTREAM-DIVERGENCE: Tandem's fork. Upstream Rune has no Android keep-awake; Tandem needs the
 * process kept alive while the app has work in flight, or Android freezes or kills it about a
 * minute after it leaves the screen.
 *
 * On Android "keep the system working" means a foreground service. The app names its own service
 * class in `<application>` meta-data [META_SERVICE]; it must call `startForeground` when started.
 * Without that meta-data [setHeld] answers false and Rust reports keep-awake as unsupported.
 *
 * The service runs only while a hold is taken AND no activity of the app is resumed: in front the
 * app needs no help, and it would only add a notification. It is started when the last activity
 * pauses (Android 12+ lets an app start a foreground service while it is still visible or in its
 * short grace after leaving), or when a hold is taken while already in the background (which
 * Android may refuse; that is logged). After the last hold is released it lingers [LINGER_MS]
 * before stopping, so a hold dropped and retaken between two runs does not need a new start from
 * the background.
 *
 * With `<application>` meta-data [META_NOTIFIED_MINUTES] set to N > 0, the service also stays
 * while the app's own notifications are showing, checked every [CHECK_MS], for at most N minutes
 * after the last hold: a force-stop (Lenovo's memory cleaner stops cached apps) removes an app's
 * notifications, so the "finished" notification would otherwise vanish before it is read.
 */
internal object RuneKeepAwake : Application.ActivityLifecycleCallbacks {
    /** `<application>` meta-data: the fully qualified class name of the app's foreground service. */
    const val META_SERVICE: String = "dev.rune.keep_awake_service"

    /** `<application>` meta-data: minutes the service may stay for the app's showing notifications. */
    const val META_NOTIFIED_MINUTES: String = "dev.rune.keep_awake_notified_minutes"

    private const val TAG: String = "RuneKeepAwake"
    private const val LINGER_MS: Long = 10_000
    private const val CHECK_MS: Long = 30_000

    private val main = Handler(Looper.getMainLooper())
    private val stopLater = Runnable { update(lingered = true) }

    // Main thread only.
    private var app: Application? = null
    private var service: Class<*>? = null
    private var notifiedMs: Long = 0
    private var releasedAt: Long = 0
    private var resumed = 0
    private var running = false

    @Volatile
    private var held = false

    /** From `RuneActivity.onCreate`: remembers the application and follows its activities. */
    fun attach(activity: Activity) {
        if (app != null) return
        val application = activity.application
        app = application
        service = serviceClass(application)
        notifiedMs = notifiedMinutes(application) * 60_000L
        application.registerActivityLifecycleCallbacks(this)
    }

    /**
     * From Rust (any thread): the first hold taken (`true`) or the last released (`false`).
     * Returns whether the app declares a keep-alive service.
     */
    @JvmStatic
    fun setHeld(value: Boolean): Boolean {
        held = value
        if (!value) releasedAt = android.os.SystemClock.elapsedRealtime()
        main.post { update(lingered = false) }
        return app == null || service != null
    }

    private fun update(lingered: Boolean) {
        val application = app ?: return
        val cls = service ?: return
        val want = held && resumed == 0
        if (want) {
            main.removeCallbacks(stopLater)
            if (running) return
            try {
                application.startForegroundService(Intent(application, cls))
                running = true
            } catch (e: Exception) {
                // ForegroundServiceStartNotAllowedException (Android 12+) when started from the background.
                Log.w(TAG, "keep-alive service not started: $e")
            }
            return
        }
        if (!running) return
        if (!held && resumed == 0 && !lingered) {
            main.removeCallbacks(stopLater)
            main.postDelayed(stopLater, LINGER_MS)
            return
        }
        if (!held && resumed == 0 && lingered && showsNotifications(application) &&
            android.os.SystemClock.elapsedRealtime() - releasedAt < notifiedMs) {
            main.removeCallbacks(stopLater)
            main.postDelayed(stopLater, CHECK_MS)
            return
        }
        main.removeCallbacks(stopLater)
        application.stopService(Intent(application, cls))
        running = false
    }

    /** Whether the app shows a notification of its own (not a service's, not a group summary). */
    private fun showsNotifications(application: Application): Boolean {
        if (notifiedMs <= 0) return false
        return try {
            val manager = application.getSystemService(NotificationManager::class.java)
            val skip = Notification.FLAG_FOREGROUND_SERVICE or Notification.FLAG_GROUP_SUMMARY
            manager.activeNotifications.any { (it.notification.flags and skip) == 0 }
        } catch (e: Exception) {
            false
        }
    }

    private fun notifiedMinutes(application: Application): Int {
        return try {
            @Suppress("DEPRECATION")
            val info = application.packageManager.getApplicationInfo(application.packageName, PackageManager.GET_META_DATA)
            info.metaData?.getInt(META_NOTIFIED_MINUTES, 0) ?: 0
        } catch (e: Exception) {
            0
        }
    }

    private fun serviceClass(application: Application): Class<*>? {
        return try {
            @Suppress("DEPRECATION")
            val info = application.packageManager.getApplicationInfo(application.packageName, PackageManager.GET_META_DATA)
            val name = info.metaData?.getString(META_SERVICE) ?: return null
            Class.forName(name)
        } catch (e: Exception) {
            Log.w(TAG, "no keep-alive service: $e")
            null
        }
    }

    override fun onActivityResumed(activity: Activity) {
        resumed += 1
        update(lingered = false)
    }

    override fun onActivityPaused(activity: Activity) {
        resumed = maxOf(0, resumed - 1)
        update(lingered = false)
    }

    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
    override fun onActivityStarted(activity: Activity) {}
    override fun onActivityStopped(activity: Activity) {}
    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
    override fun onActivityDestroyed(activity: Activity) {}
}
