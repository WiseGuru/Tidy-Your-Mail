package app.mailtidy.android

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import app.mailtidy.android.ui.App
import app.mailtidy.android.ui.MailTheme

class MainActivity : ComponentActivity() {
    private val model: MailModel by viewModels { MailModel.factory }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { MailTheme { App(model) } }
        // Nothing drawn over the app by another one can steer a tap onto a button.
        window.decorView.filterTouchesWhenObscured = true
    }

    override fun onStart() {
        super.onStart()
        model.mail.start()
    }

    override fun onStop() {
        model.mail.stop()
        super.onStop()
    }
}
