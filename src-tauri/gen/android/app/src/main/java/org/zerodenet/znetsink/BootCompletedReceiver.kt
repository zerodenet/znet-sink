package org.zerodenet.znetsink

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log

/**
 * Handles ACTION_BOOT_COMPLETED when the user explicitly enabled auto-start.
 * Disabled by default in AndroidManifest.xml and toggled via PackageManager.
 * On Android 10+ (API 29+), background activity launches are restricted by the OS,
 * so only the boot timestamp is recorded without attempting a blocked startActivity().
 */
class BootCompletedReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent?) {
    if (intent?.action != Intent.ACTION_BOOT_COMPLETED) {
      return
    }
    val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    if (!prefs.getBoolean(KEY_AUTO_START_ENABLED, false)) {
      return
    }
    val nowMs = System.currentTimeMillis()
    prefs.edit().putLong(KEY_LAST_BOOT_RECEIVED_AT_MS, nowMs).apply()
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      Log.i(
        TAG,
        "Boot completed recorded at $nowMs; skipping background activity launch on API ${Build.VERSION.SDK_INT}",
      )
      return
    }
    try {
      val launchIntent = context.packageManager.getLaunchIntentForPackage(context.packageName)
        ?: Intent(context, MainActivity::class.java)
      launchIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
      context.startActivity(launchIntent)
      Log.i(TAG, "Auto-start launch requested after ACTION_BOOT_COMPLETED")
    } catch (err: Exception) {
      Log.w(TAG, "Auto-start launch deferred by system policy: ${err.javaClass.simpleName}")
    }
  }

  companion object {
    private const val TAG = "ZNetBootReceiver"
    const val PREFS_NAME = "znet_mobile_system_integration"
    const val KEY_AUTO_START_ENABLED = "auto_start_enabled"
    const val KEY_LAST_BOOT_RECEIVED_AT_MS = "last_boot_received_at_ms"
  }
}
