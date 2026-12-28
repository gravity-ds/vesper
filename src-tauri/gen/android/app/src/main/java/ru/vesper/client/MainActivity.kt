package ru.vesper.client

import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.net.wifi.WifiManager
import android.os.Bundle
import android.util.Log
import android.view.KeyEvent
import android.view.View
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : TauriActivity() {
  private var isTelevision = false
  private var playerImmersive = false
  private var mainWebView: WebView? = null
  private var multicastLock: WifiManager.MulticastLock? = null

  private fun detectTelevision(): Boolean {
    if (intent?.getBooleanExtra("vesper_tv", false) == true) return true
    val uiMode = resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK
    if (uiMode == Configuration.UI_MODE_TYPE_TELEVISION) return true
    val pm = packageManager
    return pm.hasSystemFeature(PackageManager.FEATURE_LEANBACK) ||
      pm.hasSystemFeature(PackageManager.FEATURE_TELEVISION)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    isTelevision = detectTelevision()
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    if (isTelevision) {
      window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      applyImmersiveMode()
    }
    // Hardware/remote Back must reach the Vue app (stop playback, close
    // dialogs/menus, navigate back) instead of finishing the activity.
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val handled = VesperMediaPlugin.dispatchBack()
        if (BuildConfig.DEBUG) Log.d("VesperBack", "handleOnBackPressed handled=$handled")
        if (!handled) {
          finish()
        }
      }
    })
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    mainWebView = webView
    // Make sure the WebView is the focused Android view from the very first
    // frame; otherwise the first TV remote D-pad press is handled by native
    // view/focus traversal before DOM keydown listeners see it.
    webView.isFocusable = true
    webView.isFocusableInTouchMode = true
    // Touch apps should not zoom the whole UI with pinch/double-tap gestures.
    webView.settings.apply {
      setSupportZoom(false)
      builtInZoomControls = false
      displayZoomControls = false
      setTextZoom(100)
    }
    webView.overScrollMode = View.OVER_SCROLL_NEVER
    webView.requestFocus()
    webView.post {
      if (!isFinishing && !isDestroyed) {
        webView.requestFocus()
        webView.evaluateJavascript("window.focus()", null)
      }
    }
    if (!isTelevision) return
    // index.html classifies the platform from the UA before Vue mounts, so the
    // TV class must be present here to avoid flashing the phone layout.
    val ua = webView.settings.userAgentString ?: ""
    if (!Regex("Android TV|Leanback|GoogleTV|CrKey|BRAVIA|SmartTV", RegexOption.IGNORE_CASE).containsMatchIn(ua)) {
      webView.settings.userAgentString = "$ua Android TV"
    }
  }

  override fun onResume() {
    super.onResume()
    acquireMulticastLock()
    mainWebView?.let { view ->
      if (!view.hasFocus()) view.requestFocus()
    }
  }

  override fun onPause() {
    releaseMulticastLock()
    super.onPause()
  }

  /**
   * Android Wi-Fi drivers filter incoming broadcast/multicast datagrams unless
   * a MulticastLock is held. Without it Jellyfin LAN auto-discovery (UDP 7359)
   * sends its query but never receives the server's unicast reply on many
   * phones and TV boxes.
   */
  private fun acquireMulticastLock() {
    if (multicastLock?.isHeld == true) return
    try {
      val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager ?: return
      val lock = wifi.createMulticastLock("vesper-discovery")
      lock.setReferenceCounted(false)
      lock.acquire()
      multicastLock = lock
    } catch (_: Exception) {
      // Permission or Wi-Fi state unavailable: discovery still attempts UDP.
    }
  }

  private fun releaseMulticastLock() {
    try {
      multicastLock?.takeIf { it.isHeld }?.release()
    } catch (_: Exception) {
      // Ignore lock release failures while pausing/destroying the activity.
    }
    multicastLock = null
  }

  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
    // Chromium WebView consumes KEYCODE_BACK to navigate its own history
    // before the Activity callback sees it when canGoBack() is true. Intercept
    // Back at the Activity level so the Vue app always owns Back/Exit.
    if (event.keyCode == KeyEvent.KEYCODE_BACK) {
      if (event.action == KeyEvent.ACTION_UP && !event.isCanceled) {
        onBackPressedDispatcher.onBackPressed()
      }
      return true
    }
    return super.dispatchKeyEvent(event)
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (!hasFocus) return
    mainWebView?.let { view ->
      if (!view.hasFocus()) view.requestFocus()
    }
    if (isTelevision || playerImmersive) applyImmersiveMode()
  }

  /**
   * Adapts the edge-to-edge status bar to the poster shown underneath it:
   * older Androids get the sampled tint as the bar color, while Android 15+
   * keeps the bar transparent and only flips the icon contrast.
   */
  @Suppress("DEPRECATION")
  fun setStatusBarAppearance(colorHex: String?, darkIcons: Boolean) {
    if (isTelevision) return
    if (!colorHex.isNullOrBlank()) {
      try {
        window.statusBarColor = Color.parseColor(colorHex)
      } catch (_: IllegalArgumentException) {
        // Ignore malformed tones; icon contrast still updates below.
      }
    }
    WindowCompat.getInsetsController(window, window.decorView).isAppearanceLightStatusBars = darkIcons
  }

  /** Hides/shows system bars while the fullscreen video overlay is open. */
  fun setPlayerImmersive(enabled: Boolean) {
    if (isTelevision) {
      applyImmersiveMode()
      return
    }
    playerImmersive = enabled
    val controller = WindowCompat.getInsetsController(window, window.decorView)
    if (enabled) {
      applyImmersiveMode()
      window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    } else {
      controller.show(WindowInsetsCompat.Type.systemBars())
      window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
  }

  private fun applyImmersiveMode() {
    WindowCompat.setDecorFitsSystemWindows(window, false)
    val controller = WindowCompat.getInsetsController(window, window.decorView)
    controller.systemBarsBehavior =
      WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    controller.hide(WindowInsetsCompat.Type.systemBars())
  }
}
