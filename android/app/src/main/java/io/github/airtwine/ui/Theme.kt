package io.github.airtwine.ui

import androidx.compose.foundation.Indication
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import io.github.airtwine.Look
import io.github.airtwine.R
import kotlinx.coroutines.launch

private val LocalColors = staticCompositionLocalOf { DarkColors }

val colors: Colors
    @Composable get() = LocalColors.current

private val figtree = FontFamily(
    Font(R.font.figtree_regular, FontWeight.Normal),
    Font(R.font.figtree_medium, FontWeight.Medium),
    Font(R.font.figtree_semibold, FontWeight.SemiBold),
    Font(R.font.figtree_bold, FontWeight.Bold),
)

object Type {
    private fun style(size: Double, line: Int, weight: FontWeight) =
        TextStyle(fontFamily = figtree, fontSize = size.sp, lineHeight = line.sp, fontWeight = weight)

    val title = style(23.0, 30, FontWeight.Bold)
    val device = style(21.0, 26, FontWeight.Bold)
    val row = style(16.0, 21, FontWeight.Medium)
    val heading = style(15.0, 20, FontWeight.SemiBold)
    val button = style(15.0, 20, FontWeight.SemiBold)
    val body = style(15.0, 21, FontWeight.Normal)
    val detail = style(13.5, 18, FontWeight.Normal)
    val quick = style(13.0, 16, FontWeight.Medium)
    val tab = style(12.0, 15, FontWeight.Medium)
    val digits = style(54.0, 62, FontWeight.SemiBold).copy(fontFeatureSettings = "tnum", letterSpacing = 3.sp)
}

@Composable
fun isDark(look: Look) = look == Look.DARK || look == Look.SYSTEM && isSystemInDarkTheme()

@Composable
fun AirtwineTheme(look: Look, content: @Composable () -> Unit) {
    val colors = if (isDark(look)) DarkColors else LightColors
    CompositionLocalProvider(
        LocalColors provides colors,
        LocalIndication provides Press(colors.text),
        LocalTextSelectionColors provides TextSelectionColors(colors.accent, colors.accent.copy(alpha = .35f)),
        content = content,
    )
}

/** What is touched gets a little lighter, in its own shape. */
private data class Press(private val color: Color) : IndicationNodeFactory, Indication {
    override fun create(interactionSource: InteractionSource): DelegatableNode = PressNode(interactionSource, color)
}

private class PressNode(private val source: InteractionSource, private val color: Color) : Modifier.Node(), DrawModifierNode {
    private var pressed = false

    override fun onAttach() {
        coroutineScope.launch {
            source.interactions.collect {
                when (it) {
                    is PressInteraction.Press -> pressed = true
                    is PressInteraction.Release, is PressInteraction.Cancel -> pressed = false
                    else -> return@collect
                }
                invalidateDraw()
            }
        }
    }

    override fun ContentDrawScope.draw() {
        drawContent()
        if (pressed) drawRect(color, alpha = .08f)
    }
}
