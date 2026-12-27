package app.mailtidy.android.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

/*
 * The desktop's colors, from mail-tidy/ui/style.css. The colors of the wallpaper aren't used: red and
 * yellow mean a warning here, so nothing else may look like one.
 */
private val light = lightColorScheme(
    primary = Color(0xFF17517E), onPrimary = Color.White,
    primaryContainer = Color(0xFFE4EFF7), onPrimaryContainer = Color(0xFF15293B),
    secondary = Color(0xFF4C6273), onSecondary = Color.White,
    secondaryContainer = Color(0xFFCFDDE6), onSecondaryContainer = Color(0xFF15293B),
    tertiary = Color(0xFF744E00), onTertiary = Color.White,
    tertiaryContainer = Color(0xFFFFF6D6), onTertiaryContainer = Color(0xFF744E00),
    error = Color(0xFFA51D1D), onError = Color.White,
    errorContainer = Color(0xFFFDEAEA), onErrorContainer = Color(0xFFA51D1D),
    background = Color(0xFFF7FAFC), onBackground = Color(0xFF15293B),
    surface = Color(0xFFF7FAFC), onSurface = Color(0xFF15293B),
    surfaceVariant = Color(0xFFDFE8EE), onSurfaceVariant = Color(0xFF4C6273),
    surfaceContainerLowest = Color.White, surfaceContainerLow = Color(0xFFF0F5F8),
    surfaceContainer = Color(0xFFE8EFF4), surfaceContainerHigh = Color(0xFFE3EBF1),
    surfaceContainerHighest = Color(0xFFDFE8EE),
    outline = Color(0xFF6D8799), outlineVariant = Color(0xFFC3D1DB),
)
private val dark = darkColorScheme(
    primary = Color(0xFF8CC4F0), onPrimary = Color(0xFF0E1820),
    primaryContainer = Color(0xFF20374A), onPrimaryContainer = Color(0xFFE6EEF4),
    secondary = Color(0xFFA9BCCB), onSecondary = Color(0xFF0E1820),
    secondaryContainer = Color(0xFF35506A), onSecondaryContainer = Color(0xFFE6EEF4),
    tertiary = Color(0xFFFFD968), onTertiary = Color(0xFF332C16),
    tertiaryContainer = Color(0xFF332C16), onTertiaryContainer = Color(0xFFFFD968),
    error = Color(0xFFFFA3A3), onError = Color(0xFF341D20),
    errorContainer = Color(0xFF341D20), onErrorContainer = Color(0xFFFFA3A3),
    background = Color(0xFF0E1820), onBackground = Color(0xFFE6EEF4),
    surface = Color(0xFF0E1820), onSurface = Color(0xFFE6EEF4),
    surfaceVariant = Color(0xFF1C2D3A), onSurfaceVariant = Color(0xFFA9BCCB),
    surfaceContainerLowest = Color(0xFF0A1218), surfaceContainerLow = Color(0xFF13202A),
    surfaceContainer = Color(0xFF17242F), surfaceContainerHigh = Color(0xFF1C2D3A),
    surfaceContainerHighest = Color(0xFF233746),
    outline = Color(0xFF7890A2), outlineVariant = Color(0xFF3D5163),
)

@Composable
fun MailTheme(content: @Composable () -> Unit) =
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) dark else light, content = content)
