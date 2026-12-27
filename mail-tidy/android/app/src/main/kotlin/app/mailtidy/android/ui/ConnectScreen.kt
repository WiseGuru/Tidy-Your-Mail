package app.mailtidy.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import app.mailtidy.android.MailModel
import app.mailtidy.android.Screen
import app.mailtidy.android.engine.Failure
import app.mailtidy.android.engine.Service
import app.mailtidy.android.engine.SignInForm
import app.mailtidy.android.reason

private const val IMAP_PORT = "993"

/** What was typed. Only in memory, so that a password is never in the phone's saved screens. */
private class Typed(service: Service, address: String) {
    var service by mutableStateOf(service)
    var address by mutableStateOf(address)
    var secret by mutableStateOf("")
    var server by mutableStateOf("")
    var port by mutableStateOf(IMAP_PORT)

    val complete get() = secret.isNotBlank() && (service == Service.FASTMAIL || address.isNotBlank())

    fun form() = SignInForm(service, address.trim(), secret.trim(), server.trim(), port.toUShortOrNull() ?: 0u)
}

@Composable
fun ConnectScreen(model: MailModel, screen: Screen.Connect) {
    val typed = remember { Typed(screen.service ?: Service.FASTMAIL, screen.address) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val connect = {
        busy = true
        problem = null
        model.press {
            try {
                val account = model.mail.ask { connect(typed.form()) }
                typed.secret = ""
                model.go(Screen.Main.INBOX)
                model.mail.connected(account)
            } catch (why: Failure) {
                problem = why.reason
            } finally {
                busy = false
            }
        }
    }
    Frame(if (screen.service == null) "Connect your mail" else "Sign in again", model) { padding ->
        Centered(padding) {
            Column(
                Modifier.verticalScroll(rememberScrollState()).imePadding().padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (screen.service == null) PickService(typed.service) { typed.service = it; problem = null }
                typed.service.steps.forEachIndexed { i, step -> Text("${i + 1}. $step") }
                Fields(typed)
                problem?.let {
                    Text(
                        it,
                        Modifier.semantics { liveRegion = LiveRegionMode.Assertive },
                        MaterialTheme.colorScheme.error,
                    )
                }
                Button(
                    connect,
                    Modifier.fillMaxWidth(),
                    enabled = !busy && typed.complete,
                ) { Text(if (busy) "Connecting" else "Connect") }
                Text(
                    "Mail Tidy marks a message as read when you open it, and moves mail only when you press a " +
                        "button. It never deletes mail for good. The sign-in is kept encrypted on this phone.",
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
    }
}

@Composable
private fun PickService(chosen: Service, onChoose: (Service) -> Unit) = Column(Modifier.selectableGroup()) {
    Service.entries.forEach { service ->
        Row(
            Modifier.fillMaxWidth().selectable(
                service == chosen,
                role = Role.RadioButton,
            ) { onChoose(service) }.padding(vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            RadioButton(service == chosen, onClick = null)
            Text(service.title)
        }
    }
}

@Composable
private fun Fields(typed: Typed) {
    if (typed.service != Service.FASTMAIL) {
        Field("Email address", typed.address, KeyboardType.Email) { typed.address = it }
    }
    if (typed.service == Service.OTHER) {
        Field("Server, such as imap.example.com", typed.server, KeyboardType.Uri) { typed.server = it }
        Field("Port", typed.port, KeyboardType.Number) { typed.port = it }
    }
    Field(
        typed.service.secretName,
        typed.secret,
        KeyboardType.Password,
        PasswordVisualTransformation(),
    ) { typed.secret = it }
}

@Composable
fun Field(
    label: String,
    value: String,
    keyboard: KeyboardType,
    look: VisualTransformation = VisualTransformation.None,
    onChange: (String) -> Unit,
) = OutlinedTextField(
    value,
    onChange,
    Modifier.fillMaxWidth(),
    label = { Text(label) },
    singleLine = true,
    visualTransformation = look,
    keyboardOptions = KeyboardOptions(keyboardType = keyboard, autoCorrectEnabled = false),
)
