// Made by design/build.py, do not edit.
package io.github.airtwine.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

data class Colors(
    val window: Color,
    val panel: Color,
    val field: Color,
    val raised: Color,
    val raisedHigh: Color,
    val text: Color,
    val text2: Color,
    val text3: Color,
    val accent: Color,
    val onAccent: Color,
    val accentText: Color,
    val own: Color,
    val onOwn: Color,
    val line: Color,
)

val DarkColors = Colors(
    window = Color(0xFF131312),
    panel = Color(0xFF1E1E1C),
    field = Color(0xFF2A2A27),
    raised = Color(0xFF2C2C29),
    raisedHigh = Color(0xFF3A3A36),
    text = Color(0xFFF4F3EF),
    text2 = Color(0xFFB1AFA8),
    text3 = Color(0xFF989690),
    accent = Color(0xFFF47A55),
    onAccent = Color(0xFF25100A),
    accentText = Color(0xFFF47A55),
    own = Color(0xFF6D3121),
    onOwn = Color(0xFFFFF1EC),
    line = Color(0xFF2B2B29),
)

val LightColors = Colors(
    window = Color(0xFFEBEAE6),
    panel = Color(0xFFFBFAF8),
    field = Color(0xFFF0EFEB),
    raised = Color(0xFFEEEDE8),
    raisedHigh = Color(0xFFDBD9D2),
    text = Color(0xFF1C1B19),
    text2 = Color(0xFF5A5852),
    text3 = Color(0xFF68665F),
    accent = Color(0xFFF47A55),
    onAccent = Color(0xFF25100A),
    accentText = Color(0xFFA83C17),
    own = Color(0xFFFFDACD),
    onOwn = Color(0xFF3A1509),
    line = Color(0xFFE2E0DA),
)

object Radius {
    val panel = 20.dp
    val box = 16.dp
    val bubble = 14.dp
    val button = 12.dp
}

/** The colours of the buttons by their names: dark, light. */
val TileColors = mapOf(
    "orange" to (Color(0xFFF47A55) to Color(0xFFC04A20)),
    "red" to (Color(0xFFF0686E) to Color(0xFFC2303A)),
    "yellow" to (Color(0xFFE3B341) to Color(0xFF8F6400)),
    "green" to (Color(0xFF62BD7A) to Color(0xFF23783C)),
    "blue" to (Color(0xFF6AA7EE) to Color(0xFF2166B0)),
    "purple" to (Color(0xFFB295EC) to Color(0xFF7348BD)),
)
