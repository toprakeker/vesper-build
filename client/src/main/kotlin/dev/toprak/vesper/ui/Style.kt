package dev.toprak.vesper.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em

/** One text-style helper for every Vesper surface (Inter by default, Poppins via [family]). */
internal fun textStyle(
    size: TextUnit,
    color: Color,
    weight: FontWeight = FontWeight.Normal,
    tracking: Float = 0f,
    tabular: Boolean = false,
    family: FontFamily = VesperTokens.Type.ui,
    lineHeight: Float = 0f,
) = TextStyle(
    color = color, fontSize = size, fontWeight = weight, fontFamily = family,
    letterSpacing = tracking.em, fontFeatureSettings = if (tabular) "tnum" else null,
    lineHeight = if (lineHeight > 0f) lineHeight.em else TextUnit.Unspecified,
)

internal fun lerpColor(a: Color, b: Color, t: Float): Color = androidx.compose.ui.graphics.lerp(a, b, t.coerceIn(0f, 1f))
