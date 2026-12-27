package app.mailtidy.android

import app.mailtidy.android.ui.linkNumber
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HostileInputTest {
    @Test
    fun `a file name never leads to another folder`() {
        assertEquals("_.._etc_passwd", plainFileName("/../etc/passwd"))
        assertEquals("a_b.pdf", plainFileName("a\u0000b.pdf"))
        assertEquals("attachment", plainFileName(".."))
        assertEquals("attachment", plainFileName(""))
    }

    @Test
    fun `a long file name keeps the end, which says what it is`() {
        val name = plainFileName("x".repeat(500) + ".pdf")
        assertEquals(120, name.length)
        assertEquals("pdf", name.substringAfterLast('.'))
    }

    @Test
    fun `only the addresses that the app put there are links`() {
        assertEquals(7, linkNumber("https://link.invalid/7"))
        val others = listOf(
            "https://link.invalid/",
            "https://link.invalid/7/x",
            "https://link.invalid.evil.example/7",
            "http://link.invalid/7",
            "https://link.invalid/99999999999",
            "intent://x",
        )
        others.forEach { assertNull(it, linkNumber(it)) }
    }
}
