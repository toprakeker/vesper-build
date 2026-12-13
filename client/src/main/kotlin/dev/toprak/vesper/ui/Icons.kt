package dev.toprak.vesper.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * Line icons from Lucide (https://lucide.dev, ISC licence, lucide-static 0.469.0), the same set the launcher
 * uses. <circle>/<rect>/<line>/<polyline> were converted to path data; 24x24 viewbox, drawn as 2 px round
 * strokes (scaled with the icon). A relative "m" that started its own SVG element is written as an absolute
 * "M" here, because joined into one path it would be relative to the previous subpath (SVG spec).
 */
class LineIcon internal constructor(val data: String) {
    internal val path: Path by lazy { runCatching { PathParser().parsePathString(data).toPath() }.getOrElse { Path() } }
}

private fun icon(d: String) = LineIcon(d)

object Icons {
    val arrowRight = icon("M5 12h14 M12 5l7 7-7 7")
    val chevronRight = icon("m9 18 6-6-6-6")
    val compass = icon("m16.24 7.76-1.804 5.411a2 2 0 0 1-1.265 1.265L7.76 16.24l1.804-5.411a2 2 0 0 1 1.265-1.265z M2 12A10 10 0 1 0 22 12A10 10 0 1 0 2 12Z")
    val globe = icon("M2 12A10 10 0 1 0 22 12A10 10 0 1 0 2 12Z M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20 M2 12h20")
    val power = icon("M12 2v10 M18.4 6.6a9 9 0 1 1-12.77.04")
    val puzzle = icon("M15.39 4.39a1 1 0 0 0 1.68-.474 2.5 2.5 0 1 1 3.014 3.015 1 1 0 0 0-.474 1.68l1.683 1.682a2.414 2.414 0 0 1 0 3.414L19.61 15.39a1 1 0 0 1-1.68-.474 2.5 2.5 0 1 0-3.014 3.015 1 1 0 0 1 .474 1.68l-1.683 1.682a2.414 2.414 0 0 1-3.414 0L8.61 19.61a1 1 0 0 0-1.68.474 2.5 2.5 0 1 1-3.014-3.015 1 1 0 0 0 .474-1.68l-1.683-1.682a2.414 2.414 0 0 1 0-3.414L4.39 8.61a1 1 0 0 1 1.68.474 2.5 2.5 0 1 0 3.014-3.015 1 1 0 0 1-.474-1.68l1.683-1.682a2.414 2.414 0 0 1 3.414 0z")
    val server = icon("M4 2H20A2 2 0 0 1 22 4V8A2 2 0 0 1 20 10H4A2 2 0 0 1 2 8V4A2 2 0 0 1 4 2Z M4 14H20A2 2 0 0 1 22 16V20A2 2 0 0 1 20 22H4A2 2 0 0 1 2 20V16A2 2 0 0 1 4 14Z M6 6L6.01 6 M6 18L6.01 18")
    val settings = icon("M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z M9 12A3 3 0 1 0 15 12A3 3 0 1 0 9 12Z")
    val signal = icon("M2 20h.01 M7 20v-4 M12 20v-8 M17 20V8 M22 4v16")
    /** Lucide app-window: "the classic (vanilla) title screen" */
    val appWindow = icon("M4 4H20A2 2 0 0 1 22 6V18A2 2 0 0 1 20 20H4A2 2 0 0 1 2 18V6A2 2 0 0 1 4 4Z M10 4v4 M2 8h20 M6 4v4")
    val undo = icon("M9 14 4 9l5-5 M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11")
    val users = icon("M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2 M5 7A4 4 0 1 0 13 7A4 4 0 1 0 5 7Z M22 21v-2a4 4 0 0 0-3-3.87 M16 3.13a4 4 0 0 1 0 7.75")
    val wifiOff = icon("M12 20h.01 M8.5 16.429a5 5 0 0 1 7 0 M5 12.859a10 10 0 0 1 5.17-2.69 M19 12.859a10 10 0 0 0-2.007-1.523 M2 8.82a15 15 0 0 1 4.177-2.643 M22 8.82a15 15 0 0 0-11.288-3.764 M2 2l20 20")
    val circleCheck = icon("M2 12A10 10 0 1 0 22 12A10 10 0 1 0 2 12Z M9 12l2 2 4-4")
    val info = icon("M2 12A10 10 0 1 0 22 12A10 10 0 1 0 2 12Z M12 16v-4 M12 8h.01")
    val plus = icon("M5 12h14 M12 5v14")
    val refresh = icon("M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8 M21 3v5h-5 M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16 M8 16H3v5")
    val gamepad = icon("M6 11L10 11 M8 9L8 13 M15 12L15.01 12 M18 10L18.01 10 M17.32 5H6.68a4 4 0 0 0-3.978 3.59c-.006.052-.01.101-.017.152C2.604 9.416 2 14.456 2 16a3 3 0 0 0 3 3c1 0 1.5-.5 2-1l1.414-1.414A2 2 0 0 1 9.828 16h4.344a2 2 0 0 1 1.414.586L17 18c.5.5 1 1 2 1a3 3 0 0 0 3-3c0-1.545-.604-6.584-.685-7.258-.007-.05-.011-.1-.017-.151A4 4 0 0 0 17.32 5z")
    /** Filled play triangle with rounded corners (own drawing, for the primary action). */
    val playSolid = icon("M7 4.6C7 3.8 7.9 3.3 8.6 3.8L19.4 11.2C20 11.6 20 12.4 19.4 12.8L8.6 20.2C7.9 20.7 7 20.2 7 19.4Z")
    // media transport, filled (own drawings on the same 24 grid as playSolid)
    val pauseSolid = icon("M6 5.2C6 4.5 6.5 4 7.2 4H9.3C10 4 10.5 4.5 10.5 5.2V18.8C10.5 19.5 10 20 9.3 20H7.2C6.5 20 6 19.5 6 18.8Z M13.5 5.2C13.5 4.5 14 4 14.7 4H16.8C17.5 4 18 4.5 18 5.2V18.8C18 19.5 17.5 20 16.8 20H14.7C14 20 13.5 19.5 13.5 18.8Z")
    val nextSolid = icon("M4.5 6.1C4.5 5.3 5.4 4.8 6.1 5.3L14.2 10.9C14.8 11.3 14.8 12.2 14.2 12.6L6.1 18.2C5.4 18.7 4.5 18.2 4.5 17.4Z M17 5.5C17 5 17.4 4.6 17.9 4.6H18.6C19.1 4.6 19.5 5 19.5 5.5V18.5C19.5 19 19.1 19.4 18.6 19.4H17.9C17.4 19.4 17 19 17 18.5Z")
    val prevSolid = icon("M19.5 6.1C19.5 5.3 18.6 4.8 17.9 5.3L9.8 10.9C9.2 11.3 9.2 12.2 9.8 12.6L17.9 18.2C18.6 18.7 19.5 18.2 19.5 17.4Z M7 5.5C7 5 6.6 4.6 6.1 4.6H5.4C4.9 4.6 4.5 5 4.5 5.5V18.5C4.5 19 4.9 19.4 5.4 19.4H6.1C6.6 19.4 7 19 7 18.5Z")
    // Lucide music, volume-2, volume-x, monitor-speaker-ish "radio" for system media
    val music = icon("M9 18V5l12-2v13 M3 18A3 3 0 1 0 9 18A3 3 0 1 0 3 18Z M15 16A3 3 0 1 0 21 16A3 3 0 1 0 15 16Z")
    val volume = icon("M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z M16 9a5 5 0 0 1 0 6 M19.364 18.364a9 9 0 0 0 0-12.728")
    val volumeOff = icon("M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z M22 9l-6 6 M16 9l6 6")
    // pause menu (Lucide trophy, chart-column, log-out, wifi, clock, gauge)
    val trophy = icon("M6 9H4.5a2.5 2.5 0 0 1 0-5H6 M18 9h1.5a2.5 2.5 0 0 0 0-5H18 M4 22h16 M10 14.66V17c0 .55-.47.98-.97 1.21C7.85 18.75 7 20.24 7 22 M14 14.66V17c0 .55.47.98.97 1.21C16.15 18.75 17 20.24 17 22 M18 2H6v7a6 6 0 0 0 12 0V2Z")
    val chart = icon("M3 3v16a2 2 0 0 0 2 2h16 M18 17V9 M13 17V5 M8 17v-3")
    val logOut = icon("M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4 M16 17l5-5-5-5 M21 12H9")
    val wifi = icon("M12 20h.01 M2 8.82a15 15 0 0 1 20 0 M5 12.859a10 10 0 0 1 14 0 M8.5 16.429a5 5 0 0 1 7 0")
    val clock = icon("M2 12A10 10 0 1 0 22 12A10 10 0 1 0 2 12Z M12 6v6l4 2")
    val gauge = icon("M12 14l4-4 M3.34 19a10 10 0 1 1 17.32 0")
    val headphones = icon("M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 18 0v7a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3")
}

/** Vesper's evening-star mark: a four-point star with concave sides (own drawing, same shape as the launcher). */
object VesperMark {
    val path: Path by lazy {
        PathParser().parsePathString(
            "M12 0.5C12.7 7.2 16.8 11.3 23.5 12C16.8 12.7 12.7 16.8 12 23.5C11.3 16.8 7.2 12.7 0.5 12C7.2 11.3 11.3 7.2 12 0.5Z"
        ).toPath()
    }
}

@Composable
fun Icon(icon: LineIcon, color: Color, size: Dp = 20.dp, modifier: Modifier = Modifier, stroke: Float = 2f, filled: Boolean = false) {
    Canvas(modifier.size(size)) {
        val k = this.size.minDimension / 24f
        scale(k, k, pivot = androidx.compose.ui.geometry.Offset.Zero) {
            if (filled) drawPath(icon.path, color)
            else drawPath(icon.path, color, style = Stroke(width = stroke, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}

@Composable
fun StarMark(color: Color, size: Dp, modifier: Modifier = Modifier) {
    Canvas(modifier.size(size)) {
        val k = this.size.minDimension / 24f
        scale(k, k, pivot = androidx.compose.ui.geometry.Offset.Zero) { drawPath(VesperMark.path, color) }
    }
}