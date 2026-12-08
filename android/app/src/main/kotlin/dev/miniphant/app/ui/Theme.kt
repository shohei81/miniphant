package dev.miniphant.app.ui

import android.os.Build
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import dev.miniphant.app.SessionStatus

/** The system's own look: its dynamic colors where it has them, Material's defaults elsewhere. */
@Composable
fun MiniphantTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val colors = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            val context = LocalContext.current
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }
        dark -> darkColorScheme()
        else -> lightColorScheme()
    }
    MaterialTheme(colorScheme = colors, content = content)
}

/**
 * Status colors keep their meaning under any wallpaper-derived palette, so
 * they are fixed instead of taken from the color scheme.
 */
@Composable
private fun SessionStatus.color(): Color {
    val dark = isSystemInDarkTheme()
    return when (this) {
        SessionStatus.Working -> if (dark) Color(0xFF64B5F6) else Color(0xFF1976D2)
        SessionStatus.Blocked -> if (dark) Color(0xFFFFB74D) else Color(0xFFE65100)
        SessionStatus.Done -> if (dark) Color(0xFF81C784) else Color(0xFF2E7D32)
        SessionStatus.Idle, SessionStatus.Unknown -> MaterialTheme.colorScheme.outline
    }
}

/** Decorative: every place that shows the dot also names the status in text. */
@Composable
fun StatusDot(status: SessionStatus, modifier: Modifier = Modifier) {
    val color = status.color()
    Canvas(modifier.size(12.dp)) {
        if (status == SessionStatus.Unknown) {
            val stroke = 2.dp.toPx()
            drawCircle(color, radius = (size.minDimension - stroke) / 2, style = Stroke(stroke))
        } else {
            drawCircle(color)
        }
    }
}
