package dev.toprak.vesper.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.dev.Harness
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Space as S

/**
 * Vesper toasts: glass cards that slide in from the right edge, carry a line icon, a title and up to two lines
 * of body text, and drain an accent progress pill as their auto-dismiss timer (STYLE-NOTES §9).
 * Shown by the menu's [ToastHost] bottom-right, stacked on the play card; client-thread only.
 */
object VesperToasts {
    enum class Kind { INFO, OK, WARN }
    /** [born]: wall-clock start, so a toast keeps its remaining time when the menu is rebuilt (e.g. on resize). */
    class Toast(val id: Long, val title: String, val body: String, val kind: Kind, val millis: Long, val born: Long = System.currentTimeMillis())

    internal val live = mutableStateListOf<Toast>()

    /** The network status toast is shown once per game session, not on every visit to the menu. */
    var networkAnnounced = false
    private var next = 0L

    fun show(title: String, body: String, kind: Kind = Kind.INFO, millis: Long = 6000) {
        live += Toast(next++, title, body, kind, millis)
        while (live.size > 3) live.removeAt(0)
    }

    internal fun dismiss(id: Long) { live.removeAll { it.id == id } }
}

@Composable
fun ToastHost(width: Dp, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(S.sm), horizontalAlignment = Alignment.End) {
        for (t in VesperToasts.live) key(t.id) { ToastCard(t, width) }
    }
}

@Composable
private fun ToastCard(t: VesperToasts.Toast, width: Dp) {
    val reduced = VesperConfig.reducedMotion
    val slow = Harness.animationScale
    val enter = remember { Animatable(0f) }
    val drain = remember { Animatable(1f) }
    LaunchedEffect(t.id) {
        launch { enter.animateTo(1f, if (reduced) tween((160 * slow).toInt()) else VesperTokens.Motion.page()) }
        val left = (t.millis - (System.currentTimeMillis() - t.born)).coerceIn(0L, t.millis)
        drain.snapTo(left.toFloat() / t.millis)
        drain.animateTo(0f, tween((left * slow).toInt(), easing = LinearEasing))
        enter.animateTo(0f, if (reduced) tween((160 * slow).toInt()) else VesperTokens.Motion.page())
        VesperToasts.dismiss(t.id)
    }
    val shape = RoundedCornerShape(VesperTokens.Radius.lg)
    val (icon, tint) = when (t.kind) {
        VesperToasts.Kind.OK -> Icons.circleCheck to C.ok
        VesperToasts.Kind.WARN -> Icons.wifiOff to C.warn
        VesperToasts.Kind.INFO -> Icons.info to C.text
    }
    Box(
        Modifier
            .graphicsLayer {
                val p = enter.value
                alpha = p.coerceIn(0f, 1f)
                // enters from (and leaves to) the right edge it is anchored to
                translationX = if (reduced) 0f else (1f - p) * 40.dp.toPx()
            }
            .width(width)
            .then(if (Perf.noShadow) Modifier else Modifier.cheapShadow(shape))
            .background(C.glassStrong, shape)
            // same rim as every Vesper glass surface: light catches the top edge
            .border(1.dp, androidx.compose.ui.graphics.Brush.verticalGradient(0f to C.rimStrong, 0.35f to C.rim, 1f to C.rim), shape)
            .padding(start = S.lg, end = S.lg, top = S.md + 2.dp, bottom = S.md),
    ) {
        Column {
            Row(verticalAlignment = Alignment.Top) {
                Icon(icon, tint, 20.dp, Modifier.padding(top = 1.dp))
                Spacer(Modifier.width(S.md))
                Column(Modifier.weight(1f)) {
                    BasicText(t.title, style = textStyle(VesperTokens.Type.body, C.text, FontWeight.SemiBold, family = VesperTokens.Type.display), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Spacer(Modifier.height(2.dp))
                    BasicText(t.body, style = textStyle(VesperTokens.Type.bodySm, C.textMuted, lineHeight = 1.4f), maxLines = 3, overflow = TextOverflow.Ellipsis)
                }
            }
            Spacer(Modifier.height(S.md))
            // auto-dismiss timer: accent fill draining over a dark track
            Box(Modifier.fillMaxWidth().height(4.dp).background(C.accentSoft, RoundedCornerShape(50))) {
                Box(Modifier.fillMaxWidth(drain.value.coerceIn(0f, 1f)).height(4.dp).background(C.accent, RoundedCornerShape(50)))
            }
        }
    }
}