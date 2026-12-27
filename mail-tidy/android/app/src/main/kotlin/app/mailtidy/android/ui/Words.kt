package app.mailtidy.android.ui

import android.content.Context
import android.text.format.DateUtils
import app.mailtidy.android.engine.AiService
import app.mailtidy.android.engine.GroupName
import app.mailtidy.android.engine.Row
import app.mailtidy.android.engine.Service

/* The names and advice are the desktop's: see REVIEW in mail-tidy/ui/app.js. */

val GroupName.title: String
    get() = when (this) {
        GroupName.CONTACTS -> "Your contacts"
        GroupName.NEEDS_YOU -> "Needs you"
        GroupName.OTHERS_KNOWN -> "Others you know"
        GroupName.ACT_SOON -> "Act soon"
        GroupName.FOUND_IN_SPAM -> "Found in Spam"
        GroupName.NOT_SURE -> "Not sure"
        GroupName.SERVICES -> "Services you use"
        GroupName.REST -> "Newsletters and the rest"
        GroupName.POSSIBLE_SCAMS -> "Possible scams"
        GroupName.LIKELY_SPAM -> "Looks like spam"
    }

/** What to keep in mind with a message of this group. */
val GroupName.advice: String?
    get() = when (this) {
        GroupName.ACT_SOON ->
            "The sender's address checks out, but scams copy alerts like this one. Don't use its links. Open the " +
                "company's app, type its web address yourself, or call the number on your card or bill."
        GroupName.NOT_SURE ->
            "This may matter, but look carefully. If it asks for money, a password or a quick decision, don't use " +
                "its links. Go to the company's website or call them."
        GroupName.FOUND_IN_SPAM -> "This looks genuine. To rescue it, press Move to inbox."
        GroupName.SERVICES ->
            "If it asks for money or a password, don't use its links. Go to the company's website yourself."
        GroupName.POSSIBLE_SCAMS ->
            "Don't reply or open its attachments. Its links are switched off. If it seems to be from someone you " +
                "know, call them on a number you already have. If you're sure it's real, press Not a scam."
        GroupName.NEEDS_YOU -> "An AI model thinks that these need you. It can be wrong."
        GroupName.CONTACTS, GroupName.OTHERS_KNOWN, GroupName.REST, GroupName.LIKELY_SPAM -> null
    }

val Service.title: String
    get() = when (this) {
        Service.FASTMAIL -> "Fastmail"
        Service.GMAIL -> "Gmail"
        Service.I_CLOUD -> "iCloud Mail"
        Service.YAHOO -> "Yahoo Mail"
        Service.OTHER -> "Another service"
    }

/** What the service calls the thing to sign in with. */
val Service.secretName: String
    get() = when (this) {
        Service.FASTMAIL -> "Fastmail token"
        Service.GMAIL, Service.YAHOO -> "App password"
        Service.I_CLOUD -> "App-specific password"
        Service.OTHER -> "Password"
    }

val Service.steps: List<String>
    get() = when (this) {
        Service.FASTMAIL -> listOf(
            "In Fastmail, open Settings, then Privacy & Security.",
            "Under Connected apps & API tokens, choose Manage API tokens, then New API token.",
            "For the type, choose JMAP. Include Email and Contacts, and leave read-only access off. " +
                "Leave Email submission off.",
            "Copy the token and paste it here. The Basic plan has no tokens.",
        )
        Service.GMAIL -> listOf(
            "Your Google Account needs 2-Step Verification. App passwords aren't offered for work accounts.",
            "Go to myaccount.google.com/apppasswords and sign in.",
            "Make a password with the name Mail Tidy. Copy it and paste it here.",
        )
        Service.I_CLOUD -> listOf(
            "Go to account.apple.com and sign in. Your Apple Account needs two-factor authentication.",
            "Under Sign-In and Security, open App-Specific Passwords.",
            "Generate a password for Mail Tidy. Copy it and paste it here.",
        )
        Service.YAHOO -> listOf(
            "Sign in at login.yahoo.com and open Security.",
            "Choose the option to make an app password, with the name Mail Tidy.",
            "Copy the password and paste it here.",
        )
        Service.OTHER -> listOf(
            "Look for IMAP in your mail service's help pages. They name the server and its port.",
            "Many services want an app password instead of your usual one.",
        )
    }

/** Where the person ends the sign-in itself, after disconnecting. */
val Service.whereToRevoke: String
    get() = when (this) {
        Service.FASTMAIL -> "To end the sign-in itself, remove the token in Fastmail's settings too."
        Service.GMAIL -> "To end the sign-in itself, remove the app password in your Google Account too."
        Service.I_CLOUD -> "To end the sign-in itself, remove the password at account.apple.com too."
        Service.YAHOO -> "To end the sign-in itself, remove the app password in your Yahoo account too."
        Service.OTHER -> "If you made an app password for this app, remove it at your mail service too."
    }

/* As AI_SERVICES in mail-tidy/ui/app.js. The usual models did well in docs/AI_BENCHMARK.md. */

private const val FIREWORKS = "api.fireworks.ai"
private const val CLAUDE = "api.anthropic.com"

val AiService.title: String
    get() = when (this) {
        AiService.FIREWORKS -> "Fireworks"
        AiService.CLAUDE -> "Claude (Anthropic)"
        AiService.OTHER -> "Another that works like OpenAI's"
    }

val AiService.inSentence: String
    get() = if (this == AiService.OTHER) "this service" else title

/** Where mail goes, or null if the person types it. */
val AiService.place: String?
    get() = when (this) {
        AiService.FIREWORKS -> FIREWORKS
        AiService.CLAUDE -> CLAUDE
        AiService.OTHER -> null
    }

val AiService.usualModel: String
    get() = when (this) {
        AiService.FIREWORKS -> "accounts/fireworks/models/glm-5p3-flash"
        AiService.CLAUDE -> "claude-haiku-5-5"
        AiService.OTHER -> ""
    }

val AiService.howToGetKey: String
    get() = when (this) {
        AiService.FIREWORKS -> "Make an account at fireworks.ai, then an API key there. You pay the service for use."
        AiService.CLAUDE -> "Make an API key at platform.claude.com. You pay for use, apart from any Claude plan."
        AiService.OTHER -> "Its address has to start with https:// and work from anywhere, so not a server at home."
    }

fun nameOfPlace(place: String): String = AiService.entries.find { it.place == place }?.title ?: place

fun sentence(text: String): String = text.replaceFirstChar(Char::uppercase)

fun dollars(amount: Double): String = if (amount < 0.01) "less than $0.01" else "about $%,.2f".format(amount)

val Row.sender: String
    get() = fromName.ifBlank { fromEmail }.ifBlank { "No sender" }

val Row.title: String
    get() = subject.ifBlank { "No subject" }

fun count(n: Int, one: String, many: String = one + "s") = "%,d %s".format(n, if (n == 1) one else many)

/** The time for today's mail, and the day for older mail. */
fun shortDate(context: Context, seconds: Long): String {
    val millis = seconds * 1000
    val day = DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH
    val how = if (DateUtils.isToday(millis)) DateUtils.FORMAT_SHOW_TIME else day
    return DateUtils.formatDateTime(context, millis, how)
}

fun longDate(context: Context, seconds: Long): String =
    DateUtils.formatDateTime(
        context,
        seconds * 1000,
        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_YEAR or DateUtils.FORMAT_SHOW_TIME,
    )
