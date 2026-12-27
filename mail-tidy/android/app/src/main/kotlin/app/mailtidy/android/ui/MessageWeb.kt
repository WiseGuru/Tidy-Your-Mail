package app.mailtidy.android.ui

import android.annotation.SuppressLint
import android.net.Uri
import android.view.ViewGroup.LayoutParams
import android.webkit.CookieManager
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView

/**
 * Shows a message that `html.rs` has cleaned. This is the second lock: no scripts, no files, no
 * cookies, no way into the app, and no network unless the person asked for the pictures.
 */
@Composable
fun MessageWeb(html: String, pictures: Boolean, onLink: (Int) -> Unit, modifier: Modifier = Modifier) {
    var failed by remember(html) { mutableStateOf(false) }
    if (failed || WebView.getCurrentWebViewPackage() == null) {
        val missing = "To show messages, the phone needs Android System WebView from the Play Store."
        val why = if (failed) "This message can't be shown safely." else missing
        Text(why, modifier.padding(16.dp))
        return
    }
    AndroidView(
        factory = { context -> WebView(context).apply { lockDown() } },
        modifier = modifier,
        update = { view ->
            view.webViewClient = OnlyThisPage(pictures, onLink) { failed = true }
            if (view.tag != html) {
                view.tag = html
                view.settings.blockNetworkLoads = !pictures
                view.loadDataWithBaseURL(null, html, "text/html", "utf-8", null)
            }
        },
        onRelease = WebView::destroy,
    )
}

@SuppressLint("SetJavaScriptEnabled") // It is switched off, which the check doesn't tell apart.
private fun WebView.lockDown() {
    layoutParams = LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT)
    CookieManager.getInstance().setAcceptCookie(false)
    CookieManager.getInstance().setAcceptThirdPartyCookies(this, false)
    settings.apply {
        javaScriptEnabled = false
        allowFileAccess = false
        allowContentAccess = false
        domStorageEnabled = false
        blockNetworkLoads = true
        cacheMode = WebSettings.LOAD_NO_CACHE
        mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        setGeolocationEnabled(false)
        setSupportMultipleWindows(false)
        // Wide newsletters start zoomed out, and two fingers zoom in.
        useWideViewPort = true
        loadWithOverviewMode = true
        builtInZoomControls = true
        displayZoomControls = false
        // Without the phone's model, which would help to recognize it.
        userAgentString = "Mozilla/5.0"
    }
}

/** The number in an address that `html.rs` put in place of a link, or null for anything else. */
fun linkNumber(address: String): Int? =
    Regex("https://link\\.invalid/(\\d{1,6})").matchEntire(address)?.groupValues?.get(1)?.toIntOrNull()

private class OnlyThisPage(
    private val pictures: Boolean,
    private val onLink: (Int) -> Unit,
    private val onFailed: () -> Unit,
) : WebViewClient() {
    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
        linkNumber(request.url.toString())?.takeIf { request.hasGesture() }?.let(onLink)
        // Nothing ever opens in here.
        return true
    }

    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
        if (allowed(request.url)) null else WebResourceResponse("text/plain", "utf-8", null)

    private fun allowed(address: Uri) = when (address.scheme) {
        "data", "about" -> true
        "https" -> pictures && address.host != "link.invalid"
        else -> false
    }

    /** A message can use up its memory. Without this, that would end the whole app. */
    override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
        onFailed()
        return true
    }
}
