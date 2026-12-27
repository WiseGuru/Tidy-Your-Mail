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
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.mailtidy.android.MailModel
import app.mailtidy.android.engine.AiForm
import app.mailtidy.android.engine.AiModel
import app.mailtidy.android.engine.AiModels
import app.mailtidy.android.engine.AiService
import app.mailtidy.android.engine.AiTotal
import app.mailtidy.android.engine.AiView
import app.mailtidy.android.engine.Engine
import app.mailtidy.android.engine.Failure
import app.mailtidy.android.reason

/** What was typed. Only in memory, so that a key is never in the phone's saved screens. */
private class AiDraft(saved: AiView) {
    private val used = saved.service
    var service by mutableStateOf(saved.service ?: AiService.FIREWORKS)
        private set
    var address by mutableStateOf(saved.address)
        private set
    var model by mutableStateOf(saved.model.ifEmpty { service.usualModel })
    var key by mutableStateOf("")
    var agreed by mutableStateOf(used != null)
    var offers by mutableStateOf<AiModels?>(null)

    /** A model, a key and an agreement belong to one service, so another starts without them. */
    fun choose(other: AiService) {
        if (other == service) return
        service = other
        model = other.usualModel
        startAnew()
    }

    fun goTo(other: String) {
        address = other
        startAnew()
    }

    /** The address comes back in the form it is used in. */
    fun wasSaved(now: AiView) {
        address = now.address
        key = ""
    }

    private fun startAnew() {
        key = ""
        agreed = false
        offers = null
    }

    fun form() = AiForm(service, address, model, key, agreed)
}

@Composable
fun AiScreen(model: MailModel) {
    val saved by remember { model.watch { ai() } }.collectAsStateWithLifecycle(null)
    Frame("AI reading", model) { padding ->
        Centered(padding) {
            val now = saved
            if (now == null) Waiting("Looking") else AiSetup(model, now)
        }
    }
}

@Composable
private fun AiSetup(model: MailModel, saved: AiView) {
    val draft = remember { AiDraft(saved) }
    // What is going on, or null. Only one thing at a time.
    var busy by remember { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var done by remember { mutableStateOf<String?>(null) }
    fun run(what: String, work: suspend () -> Unit) {
        busy = what
        problem = null
        done = null
        model.press {
            try {
                work()
            } catch (why: Failure) {
                problem = why.reason
            } finally {
                busy = null
            }
        }
    }
    Column(
        Modifier.verticalScroll(rememberScrollState()).imePadding().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            "An AI model can sum up your mail, put what needs you near the top and warn you if something looks " +
                "wrong. It never changes your mail, and it can be wrong.",
        )
        PickAi(draft)
        AiFields(draft, saved)
        OutlinedButton(
            { run("Asking for the list of models") { draft.offers = model.mail.ask { aiModels(draft.form()) } } },
            enabled = busy == null,
        ) { Text("Find models") }
        draft.offers?.let { Offers(it, draft.model) { id -> draft.model = id } }
        Agree(draft)
        (problem ?: busy ?: done)?.let {
            val color = if (problem != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
            Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color)
        }
        Button(
            {
                run("Reading a practice message") {
                    val wrote = model.mail.ask { saveAi(draft.form()) }
                    draft.wasSaved(model.mail.ask { ai() })
                    done = "It works, and now reads your new mail. A practice message in short: ${wrote ?: "nothing"}"
                    model.choices.askedForAi.set(true)
                    model.mail.readWithAi()
                }
            },
            Modifier.fillMaxWidth(),
            enabled = busy == null && draft.agreed && draft.model.isNotBlank(),
        ) { Text("Try it and save") }
        InUse(saved, busy == null) { what, work -> run(what) { model.mail.ask(work) } }
        Usage(model)
    }
}

@Composable
private fun PickAi(draft: AiDraft) = Column(Modifier.selectableGroup()) {
    AiService.entries.forEach { service ->
        Choice(service == draft.service, { draft.choose(service) }) { Text(service.title) }
    }
}

@Composable
private fun Choice(chosen: Boolean, onChoose: () -> Unit, content: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().selectable(chosen, role = Role.RadioButton, onClick = onChoose).padding(vertical = 12.dp),
    horizontalArrangement = Arrangement.spacedBy(12.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    RadioButton(chosen, onClick = null)
    content()
}

@Composable
private fun AiFields(draft: AiDraft, saved: AiView) {
    Text(draft.service.howToGetKey, style = MaterialTheme.typography.bodyMedium)
    if (draft.service == AiService.OTHER) {
        Field("Address, such as https://ai.example.com/v1", draft.address, KeyboardType.Uri) { draft.goTo(it) }
    }
    val place = draft.service.place ?: saved.place.takeIf { draft.address == saved.address }
    val hasKey = place in saved.keys
    Field(
        if (hasKey) "API key (saved; leave empty to keep it)" else "API key",
        draft.key,
        KeyboardType.Password,
        PasswordVisualTransformation(),
    ) { draft.key = it }
    Field("Model", draft.model, KeyboardType.Ascii) { draft.model = it }
}

/** The models to choose from. The field above decides: a choice here only fills it in. */
@Composable
private fun Offers(offers: AiModels, chosen: String, onChoose: (String) -> Unit) {
    var words by remember(offers) { mutableStateOf("") }
    val fitting = offers.models.filter {
        words.isBlank() || "${it.name} ${it.id}".contains(words.trim(), ignoreCase = true)
    }
    val context = LocalContext.current
    val from = offers.pricesFrom?.let {
        "Prices are from models.dev, ${longDate(context, it)}. What you pay depends on how long your messages are."
    }
    val about = listOfNotNull(offers.priceProblem?.let { "Couldn't update the prices. $it" }, from)
    if (about.isNotEmpty()) Text(about.joinToString(" "), style = MaterialTheme.typography.bodySmall)
    if (offers.models.size > SHOWN) Field("Part of a name", words, KeyboardType.Text) { words = it }
    Column(Modifier.selectableGroup()) {
        fitting.take(SHOWN).forEach { offer ->
            Choice(offer.id == chosen, { onChoose(offer.id) }) { OfferLine(offer, priced = offers.pricesFrom != null) }
        }
    }
    if (fitting.isEmpty()) Text("No model has that in its name.")
    if (fitting.size > SHOWN) {
        Text(
            "${fitting.size - SHOWN} more. Type part of a name to find them.",
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

@Composable
private fun OfferLine(offer: AiModel, priced: Boolean) = Column {
    Text(offer.name, style = MaterialTheme.typography.titleSmall)
    val mark = when {
        offer.recommended -> "Recommended"
        offer.didWell -> "Did well in our tests"
        else -> null
    }
    val price = offer.dollars?.let {
        "${sentence(dollars(it))} for 1,000 messages"
    } ?: "Price not known"
    val about = listOfNotNull(mark, price.takeIf { priced })
    if (about.isNotEmpty()) {
        Text(
            about.joinToString(". "),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun Agree(draft: AiDraft) = Row(
    Modifier.toggleable(draft.agreed, role = Role.Checkbox) { draft.agreed = it }.padding(vertical = 8.dp),
    horizontalArrangement = Arrangement.spacedBy(12.dp),
) {
    Checkbox(draft.agreed, onCheckedChange = null)
    Text(
        "Send the full text and headers of mail in my inbox, and what I said about it, to " +
            "${draft.service.inSentence}: new mail after each check, and other mail when I open it. " +
            "Possible scams and likely spam are never sent. The service may keep my mail for as long as its own " +
            "rules allow.",
        style = MaterialTheme.typography.bodyMedium,
    )
}

/** Turning it off, and removing keys. */
@Composable
private fun InUse(saved: AiView, enabled: Boolean, run: (String, Engine.() -> Unit) -> Unit) {
    if (saved.service != null) {
        TextButton(
            { run("Turning it off") { turnOffAi() } },
            enabled = enabled,
        ) { Text("Turn off and delete what it wrote") }
    }
    saved.keys.forEach { place ->
        TextButton({ run("Removing the key") { removeAiKey(place) } }, enabled = enabled) {
            Text("Remove key for ${nameOfPlace(place)}")
        }
    }
}

@Composable
private fun Usage(model: MailModel) {
    val used by remember { model.watch { aiUsage() } }.collectAsStateWithLifecycle(null)
    val now = used ?: return
    Text("What it cost", style = MaterialTheme.typography.titleSmall)
    Text("Today: ${count(now.today.messages.toInt(), "message")}. ${costOf(now.today)}.")
    Text("This month: ${count(now.month.messages.toInt(), "message")}. ${costOf(now.month)}.")
    Text(
        "The cost is an estimate from public prices. The bill from the service is what counts.",
        style = MaterialTheme.typography.bodySmall,
    )
}

/** A price that the app doesn't know is never shown as nothing. */
private fun costOf(total: AiTotal): String {
    val dollars = total.dollars
    return when {
        total.requests == 0uL -> "Nothing"
        dollars == null -> "Price not known"
        total.unpriced -> "${sentence(dollars(dollars))}, and more at a price the app doesn't know"
        else -> sentence(dollars(dollars))
    }
}

/** Asks once, on the inbox. Settings has it at any time. */
@Composable
fun OfferAi(onSetUp: () -> Unit, onNotNow: () -> Unit) = Question(
    "Let an AI model help?",
    "It can sum up your mail and put what needs you near the top. You need a key for an AI service, " +
        "and your mail is sent there.",
    "Not now" to onNotNow,
    "Set up" to onSetUp,
)

private const val SHOWN = 20
