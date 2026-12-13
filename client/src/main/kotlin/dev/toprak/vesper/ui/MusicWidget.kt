package dev.toprak.vesper.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.runtime.withFrameNanos
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.dev.Harness
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import dev.toprak.vesper.media.MediaCommand
import dev.toprak.vesper.media.Seek
import dev.toprak.vesper.media.SystemMedia
import dev.toprak.vesper.media.SystemTrack
import kotlinx.coroutines.delay
import net.minecraft.client.Minecraft
import kotlin.math.PI
import kotlin.math.sin
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

/**
 * When the card shows: only while the system says something is playing. A track paused from the card (or
 * elsewhere) keeps the card for [LINGER_MS] so the play button doesn't vanish under the cursor, and the card
 * stays while it is hovered; after that a paused or missing session hides it.
 */
private const val LINGER_MS = 12_000L

private fun clock(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    return "${s / 60}:${(s % 60).toString().padStart(2, '0')}"
}

/**
 * The music card: what the system is playing (Windows media session, Linux MPRIS, macOS nowplaying-cli), with
 * previous / play-pause / next and a progress line. Minecraft's own music never shows here. Hidden when nothing
 * plays. Never blocks: the track arrives from [SystemMedia]'s own thread.
 */
@Composable
internal fun MusicWidget(mc: Minecraft, compact: Boolean, width: Dp, p: Float, reduced: Boolean, modifier: Modifier = Modifier) {
    val live = SystemMedia.track

    // one clock for the progress line and the linger timer, 4 Hz is smooth enough for a 3-minute bar
    var now by remember { mutableLongStateOf(System.nanoTime()) }
    LaunchedEffect(Unit) { while (true) { delay(250); now = System.nanoTime() } }

    val source_ = remember { MutableInteractionSource() }
    val hovered by source_.collectIsHoveredAsState()
    var lastPlayingAt by remember { mutableLongStateOf(0L) }
    if (live?.playing == true) lastPlayingAt = now
    val recent = lastPlayingAt != 0L && (now - lastPlayingAt) / 1_000_000 < LINGER_MS
    val want = live != null && (live.playing || recent || hovered)
    // keep the last track while the card fades out, so it leaves with its content
    var shownTrack by remember { mutableStateOf<SystemTrack?>(null) }
    if (want) shownTrack = live
    val presence by animateFloatAsState(if (want) 1f else 0f, if (reduced) tween(150) else M.page())
    val sys = shownTrack ?: return
    if (presence < 0.01f && !want) return

    val lit by animateFloatAsState(if (hovered) 1f else 0f, M.hover())
    val title = sys.title.ifBlank { "Unknown title" }
    val subtitle = listOf(sys.artist, sys.album).filter { it.isNotBlank() }.joinToString(" · ").ifBlank { sys.app }
    val playing = sys.playing
    val elapsed = sys.positionAt(now)
    val duration = sys.durationMs
    val label = sys.app.ifBlank { "Now playing" }

    val shape = RoundedCornerShape(R.lg + 2.dp)
    val density = LocalDensity.current.density
    Column(
        modifier
            .onGloballyPositioned { Harness.cardBounds("music-card", it.boundsInRoot(), density) }
            .graphicsLayer { val a = p * presence; alpha = a; translationY = if (reduced) 0f else (1f - a) * 14.dp.toPx() }
            .width(width)
            .cheapShadow(shape)
            .glass(shape, lit * 0.6f, false, shadow = false)
            .hoverable(source_)
            // the end inset is smaller: the transport buttons carry their own round hit area
            .padding(start = if (compact) S.md else 14.dp, end = if (compact) 6.dp else 8.dp, top = if (compact) S.md else 14.dp, bottom = if (compact) 10.dp else 12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            val art = if (compact) 44.dp else 56.dp
            ArtTile(sys, art)
            Spacer(Modifier.width(if (compact) S.md else 14.dp))
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    // the source glyph turns into a small live equaliser while something plays
                    if (playing) EqBars(Modifier, reduced) else Icon(Icons.headphones, C.textMuted, 11.dp, stroke = 2.4f)
                    Spacer(Modifier.width(5.dp))
                    BasicText(label.uppercase(), style = textStyle(if (compact) 9.5.sp else 10.sp, C.textMuted, FontWeight.SemiBold, T.capsTracking), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Spacer(Modifier.height(if (compact) 2.dp else 3.dp))
                BasicText(title, style = textStyle(if (compact) T.body else 15.sp, C.text, FontWeight.SemiBold, family = T.display), maxLines = 1, overflow = TextOverflow.Ellipsis)
                BasicText(subtitle, style = textStyle(if (compact) 11.sp else T.caption, C.textMuted), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        Spacer(Modifier.height(if (compact) 8.dp else 10.dp))
        // progress line with the transport at its end: previous / play-pause / next
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { Progress(sys, elapsed, compact, reduced) }
            Spacer(Modifier.width(if (compact) S.sm else S.md))
            TransportButton(Icons.prevSolid, "Previous", compact, enabled = sys.canPrev) { SystemMedia.send(MediaCommand.PREV) }
            PlayPauseButton(playing, compact, enabled = sys.canToggle) { SystemMedia.send(MediaCommand.TOGGLE) }
            TransportButton(Icons.nextSolid, "Next", compact, enabled = sys.canNext,
                Modifier.onGloballyPositioned { Harness.cardBounds("music-next", it.boundsInRoot(), density) }) {
                SystemMedia.send(MediaCommand.NEXT)
            }
        }
    }
}

@Composable
private fun ArtTile(sys: SystemTrack, size: Dp) {
    val shape = RoundedCornerShape(R.md + 2.dp)
    Box(
        Modifier.size(size).clip(shape)
            .background(Brush.linearGradient(listOf(Color(0xFF26315A), Color(0xFF141A2B))), shape)
            .border(1.dp, C.rim, shape),
        contentAlignment = Alignment.Center,
    ) {
        val img = SystemMedia.art
        if (img != null && img.first == sys.artId) {
            Image(img.second, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else {
            Icon(Icons.music, C.text.copy(alpha = 0.8f), size * 0.42f, stroke = 1.8f)
        }
    }
}

@Composable
private fun EqBars(modifier: Modifier, reduced: Boolean) {
    var t by remember { mutableLongStateOf(0L) }
    if (!reduced) LaunchedEffect(Unit) { while (true) withFrameMillis { t = it } }
    Box(modifier.size(11.dp, 10.dp)) {
        Canvas(Modifier.fillMaxSize()) {
            val w = size.width / 5f
            for (i in 0 until 3) {
                val phase = t / 1000f * (2.1f + i * 0.7f) * 2f * PI.toFloat() + i * 1.7f
                val h = if (reduced) 0.6f else 0.35f + 0.65f * (0.5f + 0.5f * sin(phase))
                val x = i * 2 * w
                drawRoundRect(C.accentHover, Offset(x, size.height * (1f - h)), Size(w, size.height * h), CornerRadius(w / 2, w / 2))
            }
        }
    }
}

@Composable
private fun PlayPauseButton(playing: Boolean, compact: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val focused by src.collectIsFocusedAsState()
    val pressed by src.collectIsPressedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed) 0.92f else 1f, M.press())
    // the icon swaps with a quick cross-scale, so play <-> pause reads as one control changing state
    val swap by animateFloatAsState(if (playing) 1f else 0f, M.hover())
    val d = if (compact) 30.dp else 34.dp
    Box(
        Modifier.size(d)
            .graphicsLayer { scaleX = press * (1f + 0.04f * lit); scaleY = press * (1f + 0.04f * lit); alpha = if (enabled) 1f else 0.4f }
            .background(lerpColor(C.text.copy(alpha = 0.92f), Color.White, lit), CircleShape)
            .then(if (focused) Modifier.border(2.dp, C.focus, CircleShape) else Modifier)
            .clip(CircleShape)
            .clickable(enabled = enabled, interactionSource = src, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        val ic = if (compact) 14.dp else 16.dp
        Icon(Icons.playSolid, C.bgDeep, ic, Modifier.graphicsLayer { alpha = 1f - swap; val s = 0.6f + 0.4f * (1f - swap); scaleX = s; scaleY = s; translationX = 1.dp.toPx() }, filled = true)
        Icon(Icons.pauseSolid, C.bgDeep, ic, Modifier.graphicsLayer { alpha = swap; val s = 0.6f + 0.4f * swap; scaleX = s; scaleY = s }, filled = true)
    }
}

@Composable
private fun TransportButton(icon: LineIcon, label: String, compact: Boolean, enabled: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val focused by src.collectIsFocusedAsState()
    val pressed by src.collectIsPressedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed) 0.88f else 1f, M.press())
    val d = if (compact) 28.dp else 32.dp
    Box(
        modifier.size(d)
            .graphicsLayer { scaleX = press; scaleY = press; alpha = if (enabled) 1f else 0.35f }
            .background(Color.White.copy(alpha = 0.08f * lit), CircleShape)
            .then(if (focused) Modifier.border(2.dp, C.focus, CircleShape) else Modifier)
            .clip(CircleShape)
            .clickable(enabled = enabled, interactionSource = src, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, lerpColor(C.textMuted, C.text, lit), if (compact) 13.dp else 15.dp, filled = true) }
}

/**
 * Elapsed / bar / length. The fill is drawn from the track's own clock every frame while playing (no stepping
 * between polls). When the player accepts seeks the bar takes a click or a drag (the fill follows the pointer, the
 * player gets the spot on release), shows a thumb and a time bubble on hover, and Left/Right step 5 s when focused.
 * Otherwise it is read-only.
 */
@Composable
private fun Progress(sys: SystemTrack, elapsed: Long, compact: Boolean, reduced: Boolean) {
    val duration = sys.durationMs
    val known = duration > 0
    val seekable = known && sys.canSeek
    val playing = sys.playing
    // per-frame clock, read only in the draw lambda: redraws the bar without recomposing the card
    var frameNow by remember { mutableLongStateOf(System.nanoTime()) }
    if (playing && !reduced) LaunchedEffect(Unit) { while (true) withFrameNanos { frameNow = System.nanoTime() } }

    var barWidth by remember { mutableStateOf(0f) }
    var hoverX by remember { mutableStateOf<Float?>(null) }
    var dragFrac by remember { mutableStateOf<Float?>(null) }
    val src = remember { MutableInteractionSource() }
    val focused by src.collectIsFocusedAsState()
    val active = seekable && (hoverX != null || dragFrac != null || focused)
    val grow by animateFloatAsState(if (active) 1f else 0f, M.hover())
    val density = LocalDensity.current.density

    Row(verticalAlignment = Alignment.CenterVertically) {
        val ts = textStyle(if (compact) 10.sp else 11.sp, C.textMuted, FontWeight.Medium, tabular = true)
        val drag = dragFrac
        val leftTime = if (drag != null) Seek.target(drag, duration) else elapsed
        BasicText(
            if (known || elapsed > 0) clock(leftTime) else "–:––", Modifier.widthIn(min = 30.dp),
            style = if (drag != null) ts.copy(color = C.text) else ts,
        )
        Spacer(Modifier.width(S.sm))
        Box(
            Modifier.weight(1f).height(16.dp)
                .onGloballyPositioned { barWidth = it.size.width.toFloat(); if (seekable) Harness.cardBounds("music-bar", it.boundsInRoot(), density) }
                .then(if (!seekable) Modifier else Modifier
                    .focusable(interactionSource = src)
                    .onKeyEvent { e ->
                        if (e.type != KeyEventType.KeyDown) return@onKeyEvent false
                        val step = when (e.key) { Key.DirectionLeft -> -5000L; Key.DirectionRight -> 5000L; else -> return@onKeyEvent false }
                        SystemMedia.seek((sys.positionAt() + step).coerceIn(0L, duration)); true
                    }
                    .pointerInput(sys.title, duration) {
                        awaitPointerEventScope {
                            while (true) {
                                val e = awaitPointerEvent()
                                hoverX = when (e.type) {
                                    PointerEventType.Exit -> null
                                    else -> e.changes.firstOrNull()?.position?.x
                                }
                            }
                        }
                    }
                    .pointerInput(sys.title, duration) {
                        awaitEachGesture {
                            val down = awaitFirstDown()
                            down.consume()
                            dragFrac = Seek.fraction(down.position.x, size.width.toFloat())
                            while (true) {
                                val ev = awaitPointerEvent()
                                val c = ev.changes.firstOrNull { it.id == down.id } ?: break
                                if (!c.pressed) break
                                dragFrac = Seek.fraction(c.position.x, size.width.toFloat())
                                hoverX = c.position.x
                                c.consume()
                            }
                            dragFrac?.let { SystemMedia.seek(Seek.target(it, duration)) }
                            dragFrac = null
                        }
                    }),
            contentAlignment = Alignment.CenterStart,
        ) {
            Canvas(Modifier.fillMaxWidth().height(16.dp)) {
                val h = (4f + 2f * grow) * density
                val y = (size.height - h) / 2f
                val r = CornerRadius(h / 2f, h / 2f)
                drawRoundRect(Color.White.copy(alpha = 0.12f + 0.06f * grow), Offset(0f, y), Size(size.width, h), r)
                if (known) {
                    val f = dragFrac ?: (sys.positionAt(if (playing && !reduced) frameNow else System.nanoTime()).toFloat() / duration).coerceIn(0f, 1f)
                    val w = size.width * f
                    if (w > 0.5f) drawRoundRect(Brush.horizontalGradient(listOf(C.accentHover, if (playing) C.text else C.textMuted), 0f, w.coerceAtLeast(1f)),
                        Offset(0f, y), Size(w, h), r)
                    if (seekable && grow > 0.01f) {
                        // hover preview: a faint fill up to the pointer
                        hoverX?.takeIf { dragFrac == null }?.let { hx -> if (hx > w) drawRoundRect(Color.White.copy(alpha = 0.10f * grow), Offset(w, y), Size((hx - w).coerceAtMost(size.width - w), h), r) }
                        drawCircle(Color.White.copy(alpha = grow), radius = (3f + 3f * grow) * density, center = Offset(w.coerceIn(0f, size.width), size.height / 2f))
                    }
                }
                if (focused) drawRoundRect(C.focus, Offset(0f, 0f), Size(size.width, size.height), CornerRadius(size.height / 2f, size.height / 2f),
                    style = androidx.compose.ui.graphics.drawscope.Stroke(1.5f * density))
            }
            // time bubble over the pointer (or the drag)
            val bx = dragFrac?.let { it * barWidth } ?: hoverX
            if (seekable && bx != null) {
                var bubbleW by remember { mutableStateOf(0) }
                val target = Seek.target(Seek.fraction(bx, barWidth), duration)
                Box(
                    Modifier
                        .onGloballyPositioned { bubbleW = it.size.width }
                        .offset { IntOffset((bx - bubbleW / 2f).toInt().coerceIn(0, (barWidth - bubbleW).toInt().coerceAtLeast(0)), (-22 * density).toInt()) }
                        .wrapContentSize(unbounded = true)
                        .background(C.bgDeep.copy(alpha = 0.92f), RoundedCornerShape(6.dp))
                        .border(1.dp, C.rim, RoundedCornerShape(6.dp))
                        .padding(horizontal = 6.dp, vertical = 2.dp),
                ) { BasicText(clock(target), style = ts.copy(color = C.text)) }
            }
        }
        Spacer(Modifier.width(S.sm))
        BasicText(if (known) clock(duration) else "–:––", style = ts.copy(textAlign = androidx.compose.ui.text.style.TextAlign.End), modifier = Modifier.widthIn(min = 30.dp))
    }
}
