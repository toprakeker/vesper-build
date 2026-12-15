@file:OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dev.toprak.vesper.vconfig

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.ui.layout.boundsInRoot
import dev.toprak.vesper.ui.kit.sliderInput
import dev.toprak.vesper.ui.kit.pointInput
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.LineIcon
import dev.toprak.vesper.ui.lerpColor
import dev.toprak.vesper.ui.textStyle
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T
import java.util.Locale
import kotlin.math.roundToInt

// Vesper's own controls for VesperConfig: navy glass, one electric-blue accent for "on"/selected, springs on
// every state change (hover, press, knob), tabular numbers. Every control reads its value on each recomposition
// (Vc.revision bumps after each write), so an option a mod changes from code shows up too.

internal const val CONTROL_H = 30

@Composable
internal fun rememberHover(): Triple<MutableInteractionSource, Float, Boolean> {
    val src = remember { MutableInteractionSource() }
    val h by src.collectIsHoveredAsState()
    val f by src.collectIsFocusedAsState()
    val lit by animateFloatAsState(if (h || f) 1f else 0f, M.hover())
    return Triple(src, lit, f)
}

/** iOS-style switch, knob on a critically damped spring. */
@Composable
internal fun VcSwitch(on: Boolean, enabled: Boolean = true, probe: String? = null, onChange: (Boolean) -> Unit) {
    if (probe != null) dev.toprak.vesper.dev.Probe.visual(probe, on)
    val (src, lit, focused) = rememberHover()
    val t by animateFloatAsState(if (on) 1f else 0f, M.page())
    val shape = RoundedCornerShape(50)
    Box(
        Modifier.size(40.dp, 22.dp).clip(shape)
            .background(lerpColor(lerpColor(C.surfaceActive, C.strokeStrong, lit * 0.6f), lerpColor(C.accent, C.accentHover, lit), t), shape)
            .then(if (focused) Modifier.border(2.dp, C.focus, shape) else Modifier.border(1.dp, Color.White.copy(alpha = 0.08f + 0.06f * lit), shape))
            .clickable(interactionSource = src, indication = null, enabled = enabled) { onChange(!on) }
            .graphicsLayer { alpha = if (enabled) 1f else 0.4f },
    ) {
        Box(Modifier.offset(x = (3 + 18 * t).dp, y = 3.dp).size(16.dp).background(Color.White, CircleShape))
    }
}

@Composable
internal fun VcCheckbox(on: Boolean, enabled: Boolean = true, probe: String? = null, onChange: (Boolean) -> Unit) {
    if (probe != null) dev.toprak.vesper.dev.Probe.visual(probe, on)
    val (src, lit, focused) = rememberHover()
    val t by animateFloatAsState(if (on) 1f else 0f, M.press())
    val shape = RoundedCornerShape(R.xs + 1.dp)
    Box(
        Modifier.size(20.dp).clip(shape)
            .background(lerpColor(C.surfaceActive, C.accent, t), shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(C.strokeStrong, C.rimStrong, lit), shape)
            .clickable(interactionSource = src, indication = null, enabled = enabled) { onChange(!on) }
            .graphicsLayer { alpha = if (enabled) 1f else 0.4f },
        contentAlignment = Alignment.Center,
    ) {
        if (t > 0.01f) Icon(VcIcons.check, C.onAccent.copy(alpha = t), 14.dp, stroke = 3f)
    }
}

internal fun fmtNum(v: Float, whole: Boolean, step: Float): String = when {
    whole -> v.roundToInt().toString()
    step >= 1f -> v.roundToInt().toString()
    step >= 0.1f || step == 0f -> String.format(Locale.ROOT, "%.1f", v).removeSuffix(".0")
    else -> String.format(Locale.ROOT, "%.2f", v)
}

internal fun snap(v: Float, min: Float, max: Float, step: Float, whole: Boolean): Float {
    // another mod's slider metadata can be inverted (max < min): don't let coerceIn throw inside the page
    if (!(max >= min)) return v
    var x = v.coerceIn(min, max)
    if (step > 0f) x = (min + ((x - min) / step).roundToInt() * step).coerceIn(min, max)
    if (whole) x = x.roundToInt().toFloat()
    return x
}

/** Slider with 1:1 drag (respects where it was grabbed: the thumb never jumps under the pointer), arrow keys. */
@Composable
internal fun VcSlider(
    value: Float, min: Float, max: Float, step: Float, whole: Boolean, unit: String?, enabled: Boolean = true,
    width: Dp = 220.dp, onChange: (Float) -> Unit, onCommit: (Float) -> Unit,
) {
    val (src, lit, focused) = rememberHover()
    var live by remember { mutableStateOf<Float?>(null) }
    val shownV = live ?: value
    val frac = if (max > min) ((shownV - min) / (max - min)).coerceIn(0f, 1f) else 0f
    val anim by animateFloatAsState(frac, if (live != null) androidx.compose.animation.core.snap<Float>() else M.page<Float>())
    var widthPx by remember { mutableFloatStateOf(1f) }
    var grab by remember { mutableFloatStateOf(0f) }
    val focusReq = remember { androidx.compose.ui.focus.FocusRequester() }
    val pad = with(LocalDensity.current) { 8.dp.toPx() }
    fun at(x: Float) = snap(min + ((x - pad) / (widthPx - 2 * pad)).coerceIn(0f, 1f) * (max - min), min, max, step, whole)
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(
            Modifier.width(width).height(26.dp)
                .onGloballyPositioned { widthPx = it.size.width.toFloat() }
                .focusRequester(focusReq)
                .clickable(interactionSource = src, indication = null, enabled = enabled) {}
                .onPreviewKeyEvent { e ->
                    if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                    val d = if (step > 0) step else (max - min) / 100f
                    when (e.key) {
                        Key.DirectionLeft -> { val n = snap(value - d, min, max, step, whole); onCommit(n); true }
                        Key.DirectionRight -> { val n = snap(value + d, min, max, step, whole); onCommit(n); true }
                        else -> false
                    }
                }
                .sliderInput(
                    enabled,
                    onPress = { x, w ->
                        runCatching { focusReq.requestFocus() }
                        widthPx = w
                        // grabbed on the thumb: keep the grab offset (the thumb never jumps under the pointer)
                        val thumbX = pad + frac * (widthPx - 2 * pad)
                        grab = if (kotlin.math.abs(x - thumbX) < pad * 1.6f) x - thumbX else 0f
                        live = at(x - grab); onChange(live!!)
                    },
                    onMove = { x, _ -> live = at(x - grab); onChange(live!!) },
                    onRelease = { live?.let(onCommit); live = null },
                    wheelActive = { focused },
                    onWheel = { n -> val d = if (step > 0) step else (max - min) / 100f; onCommit(snap(value + d * n, min, max, step, whole)) },
                ),
        ) {
            Canvas(Modifier.matchParentSize()) {
                val cy = size.height / 2
                val left = pad; val right = size.width - pad
                val track = 4.dp.toPx()
                drawRoundRect(C.surfaceActive, Offset(left, cy - track / 2), Size(right - left, track), CornerRadius(track))
                val x = left + anim * (right - left)
                drawRoundRect(lerpColor(C.accent, C.accentHover, lit), Offset(left, cy - track / 2), Size(x - left, track), CornerRadius(track))
                val r = (7f + 1.5f * lit).dp.toPx()
                drawCircle(Color.Black.copy(alpha = 0.35f), r + 1.dp.toPx(), Offset(x, cy + 1.5f.dp.toPx()))
                drawCircle(Color.White, r, Offset(x, cy))
                if (focused) drawCircle(C.focus, r + 3.dp.toPx(), Offset(x, cy), style = Stroke(2.dp.toPx()))
            }
        }
        Spacer(Modifier.width(S.sm))
        BasicText(fmtNum(shownV, whole, step) + (unit?.let { " $it" } ?: ""),
            Modifier.widthIn(min = 44.dp), style = textStyle(T.bodySm, C.text, FontWeight.Medium, tabular = true), maxLines = 1)
    }
}

/** Text field in the Vesper style; commits on Enter or when it loses focus. */
@Composable
internal fun VcTextField(
    value: String, placeholder: String? = null, width: Dp = 220.dp, enabled: Boolean = true, secure: Boolean = false,
    tabular: Boolean = false, onFocus: (Boolean) -> Unit = {}, onCommit: (String) -> Unit, onLive: ((String) -> Unit)? = null,
    leading: LineIcon? = null, modifier: Modifier = Modifier,
) {
    var text by remember(value) { mutableStateOf(value) }
    var focused by remember { mutableStateOf(false) }
    val (src, lit, _) = rememberHover()
    val shape = RoundedCornerShape(R.sm)
    Row(
        modifier.width(width).height(CONTROL_H.dp).clip(shape)
            .background(lerpColor(C.bgDeep.copy(alpha = 0.6f), C.bgDeep.copy(alpha = 0.85f), if (focused) 1f else lit * 0.5f), shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(C.stroke, C.strokeStrong, lit), shape)
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (leading != null) { Icon(leading, C.textMuted, 15.dp); Spacer(Modifier.width(S.sm)) }
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
            if (text.isEmpty() && placeholder != null) BasicText(placeholder, style = textStyle(T.bodySm, C.textFaint), maxLines = 1)
            BasicTextField(
                value = if (secure && !focused) "•".repeat(text.length) else text,
                onValueChange = { if (!(secure && !focused)) { text = it; onLive?.invoke(it) } },
                enabled = enabled,
                singleLine = true,
                interactionSource = src,
                textStyle = textStyle(T.bodySm, C.text, tabular = tabular),
                cursorBrush = SolidColor(C.focus),
                modifier = Modifier.fillMaxWidth()
                    .onFocusChanged { s ->
                        if (focused && !s.isFocused && text != value) onCommit(text)
                        focused = s.isFocused; onFocus(s.isFocused)
                    }
                    .onPreviewKeyEvent { e ->
                        if (e.type == KeyEventType.KeyDown && (e.key == Key.Enter || e.key == Key.NumPadEnter)) { onCommit(text); true } else false
                    },
            )
        }
    }
}

/** Number with − / + steppers (hold-free, one step per click) and direct typing. */
@Composable
internal fun VcNumber(value: Float, min: Float, max: Float, step: Float, whole: Boolean, unit: String?, enabled: Boolean, onCommit: (Float) -> Unit) {
    val d = if (step > 0f) step else if (whole) 1f else 0.1f
    Row(verticalAlignment = Alignment.CenterVertically) {
        StepButton(VcIcons.minus, enabled && value > min) { onCommit(snap(value - d, min, max, step, whole)) }
        Spacer(Modifier.width(6.dp))
        VcTextField(fmtNum(value, whole, step), width = 84.dp, enabled = enabled, tabular = true, onCommit = { s ->
            s.replace(',', '.').trim().toFloatOrNull()?.let { onCommit(snap(it, min, max, step, whole)) }
        })
        Spacer(Modifier.width(6.dp))
        StepButton(Icons.plus, enabled && value < max) { onCommit(snap(value + d, min, max, step, whole)) }
        if (unit != null) { Spacer(Modifier.width(S.sm)); BasicText(unit, style = textStyle(T.bodySm, C.textMuted)) }
    }
}

@Composable
private fun StepButton(icon: LineIcon, enabled: Boolean, onClick: () -> Unit) {
    val (src, lit, focused) = rememberHover()
    val pressed by src.collectIsPressedAsState()
    val press by animateFloatAsState(if (pressed) M.PRESS_SCALE else 1f, M.press())
    val shape = RoundedCornerShape(R.sm)
    Box(
        Modifier.size(CONTROL_H.dp).graphicsLayer { scaleX = press; scaleY = press; alpha = if (enabled) 1f else 0.35f }
            .clip(shape).background(lerpColor(C.surfaceRaised, C.surfaceHover, lit), shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else C.stroke, shape)
            .clickable(interactionSource = src, indication = null, enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, C.text, 14.dp) }
}

/** Quiet button (secondary actions); [primary] = the one blue action of a view. */
@Composable
internal fun VcButton(label: String, icon: LineIcon? = null, primary: Boolean = false, danger: Boolean = false, enabled: Boolean = true,
                      modifier: Modifier = Modifier, onClick: () -> Unit) {
    val (src, lit, focused) = rememberHover()
    val pressed by src.collectIsPressedAsState()
    val press by animateFloatAsState(if (pressed) M.PRESS_SCALE else 1f, M.press())
    val shape = RoundedCornerShape(R.sm)
    val bg = when {
        primary -> lerpColor(C.accent, C.accentHover, lit)
        danger -> lerpColor(C.danger.copy(alpha = 0.14f), C.danger.copy(alpha = 0.24f), lit)
        else -> lerpColor(Color.White.copy(alpha = 0.04f), Color.White.copy(alpha = 0.10f), lit)
    }
    val fg = when { primary -> C.onAccent; danger -> C.danger; else -> C.text }
    Row(
        modifier.height(CONTROL_H.dp).graphicsLayer { scaleX = press; scaleY = press; alpha = if (enabled) 1f else 0.4f }
            .clip(shape).background(bg, shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else if (primary) Color.White.copy(alpha = 0.16f) else lerpColor(C.rimStrong, Color.White.copy(alpha = 0.3f), lit), shape)
            .clickable(interactionSource = src, indication = null, enabled = enabled, onClick = onClick)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.Center,
    ) {
        if (icon != null) { Icon(icon, fg, 14.dp); Spacer(Modifier.width(6.dp)) }
        BasicText(label, style = textStyle(T.bodySm, fg, FontWeight.Medium, family = T.display), maxLines = 1)
    }
}

/** Dropdown that opens in place (an inline list under the field, no floating window to fight the scroll). */
@Composable
internal fun VcDropdown(options: List<String>, selected: Int, enabled: Boolean, width: Dp = 220.dp, probe: String? = null, onSelect: (Int) -> Unit) {
    if (probe != null) dev.toprak.vesper.dev.Probe.visual(probe, selected)
    var open by remember { mutableStateOf(false) }
    val (src, lit, focused) = rememberHover()
    val shape = RoundedCornerShape(R.sm)
    val turn by animateFloatAsState(if (open) 1f else 0f, M.press())
    // an opened list near the bottom of the page scrolls itself into view
    val bring = remember { androidx.compose.foundation.relocation.BringIntoViewRequester() }
    androidx.compose.runtime.LaunchedEffect(open) { if (open) { kotlinx.coroutines.delay(60); runCatching { bring.bringIntoView() } } }
    Column(Modifier.width(width).bringIntoViewRequester(bring)) {
        Row(
            Modifier.fillMaxWidth().height(CONTROL_H.dp).clip(shape)
                .background(lerpColor(C.surfaceRaised, C.surfaceHover, lit), shape)
                .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(C.stroke, C.strokeStrong, lit), shape)
                .clickable(interactionSource = src, indication = null, enabled = enabled) { open = !open }
                .padding(horizontal = 10.dp).graphicsLayer { alpha = if (enabled) 1f else 0.4f },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicText(options.getOrElse(selected) { "—" }, Modifier.weight(1f), style = textStyle(T.bodySm, C.text, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(VcIcons.chevronDown, C.textMuted, 14.dp, Modifier.graphicsLayer { rotationZ = 180f * turn })
        }
        if (open) {
            Spacer(Modifier.height(4.dp))
            Column(
                Modifier.fillMaxWidth().clip(shape).background(C.glassStrong, shape).border(1.dp, C.rimStrong, shape).padding(4.dp),
            ) {
                options.forEachIndexed { i, o ->
                    val (isrc, ilit, ifocus) = rememberHover()
                    Row(
                        Modifier.fillMaxWidth().height(26.dp).clip(RoundedCornerShape(R.xs))
                            .background(if (i == selected) C.accentSoft else C.surfaceHover.copy(alpha = ilit), RoundedCornerShape(R.xs))
                            .then(if (ifocus) Modifier.border(2.dp, C.focus, RoundedCornerShape(R.xs)) else Modifier)
                            .then(if (VcHarness.enabled) Modifier.onGloballyPositioned { VcHarness.bounds("dd-item-$i", it.boundsInRoot()) } else Modifier)
                            .clickable(interactionSource = isrc, indication = null) { open = false; onSelect(i) }
                            .padding(horizontal = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        BasicText(o, Modifier.weight(1f), style = textStyle(T.bodySm, if (i == selected) C.text else C.textMuted, if (i == selected) FontWeight.SemiBold else FontWeight.Normal), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (i == selected) Icon(VcIcons.check, C.focus, 13.dp)
                    }
                }
            }
        }
    }
}

/** Segmented control (radio options, up to ~4 short labels). */
@Composable
internal fun VcSegmented(options: List<String>, selected: Int, enabled: Boolean, onSelect: (Int) -> Unit) {
    val shape = RoundedCornerShape(R.sm)
    Row(Modifier.height(CONTROL_H.dp).clip(shape).background(C.bgDeep.copy(alpha = 0.6f), shape).border(1.dp, C.stroke, shape).padding(3.dp)) {
        options.forEachIndexed { i, o ->
            val (src, lit, focused) = rememberHover()
            val sel by animateFloatAsState(if (i == selected) 1f else 0f, M.page())
            val inner = RoundedCornerShape(R.xs + 2.dp)
            Box(
                Modifier.height((CONTROL_H - 6).dp).clip(inner)
                    .background(lerpColor(C.surfaceHover.copy(alpha = 0.6f * lit), C.surfaceActive, sel), inner)
                    .then(if (focused) Modifier.border(2.dp, C.focus, inner) else Modifier)
                    .clickable(interactionSource = src, indication = null, enabled = enabled) { onSelect(i) }
                    .padding(horizontal = 10.dp),
                contentAlignment = Alignment.Center,
            ) { BasicText(o, style = textStyle(T.caption, lerpColor(C.textMuted, C.text, maxOf(sel, lit)), FontWeight.Medium), maxLines = 1) }
        }
    }
}

/** Toggle chips (multi-select options). */
@Composable
internal fun VcChips(options: List<String>, selected: Set<Int>, enabled: Boolean, onToggle: (Int) -> Unit) {
    androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        options.forEachIndexed { i, o -> Chip(o, i in selected, enabled) { onToggle(i) } }
    }
}

@Composable
internal fun Chip(label: String, on: Boolean, enabled: Boolean = true, icon: LineIcon? = null, onClick: () -> Unit) {
    val (src, lit, focused) = rememberHover()
    val t by animateFloatAsState(if (on) 1f else 0f, M.press())
    val shape = RoundedCornerShape(50)
    Row(
        Modifier.height(28.dp).clip(shape)
            .background(lerpColor(Color.White.copy(alpha = 0.04f + 0.05f * lit), C.accentSoft.copy(alpha = 0.32f), t), shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(lerpColor(C.stroke, C.strokeStrong, lit), C.accent, t), shape)
            .clickable(interactionSource = src, indication = null, enabled = enabled, onClick = onClick)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) { Icon(icon, lerpColor(C.textMuted, C.text, t), 13.dp); Spacer(Modifier.width(6.dp)) }
        BasicText(label, style = textStyle(T.caption, lerpColor(C.textMuted, C.text, maxOf(t, lit)), FontWeight.Medium), maxLines = 1)
    }
}

// ------------------------------------------------------------------------------------------------- colour

internal data class Hsva(val h: Float, val s: Float, val v: Float, val a: Float) {
    fun argb(): Int {
        val c = java.awt.Color.HSBtoRGB(h, s, v) and 0xFFFFFF
        return ((a * 255f).roundToInt().coerceIn(0, 255) shl 24) or c
    }
    companion object {
        fun of(argb: Int): Hsva {
            val hsb = java.awt.Color.RGBtoHSB((argb shr 16) and 255, (argb shr 8) and 255, argb and 255, null)
            return Hsva(hsb[0], hsb[1], hsb[2], ((argb ushr 24) and 255) / 255f)
        }
    }
}

internal fun hex(argb: Int, alpha: Boolean) = if (alpha) String.format(Locale.ROOT, "#%08X", argb) else String.format(Locale.ROOT, "#%06X", argb and 0xFFFFFF)

internal fun parseHex(s: String, alpha: Boolean): Int? {
    val h = s.trim().removePrefix("#")
    return when (h.length) {
        6 -> (0xFF000000.toInt() or h.toLong(16).toInt())
        8 -> if (alpha) h.toLong(16).toInt() else (0xFF000000.toInt() or (h.toLong(16).toInt() and 0xFFFFFF))
        else -> null
    }
}

/** Swatch + inline picker: saturation/value square, hue bar, alpha bar (when the option has alpha), hex field. */
@Composable
internal fun VcColor(argb: Int, alpha: Boolean, enabled: Boolean, chroma: Boolean?, onChroma: ((Boolean) -> Unit)?, onCommit: (Int) -> Unit) {
    var open by remember { mutableStateOf(false) }
    // one state holder for the control's whole life (0.5.0 keyed it by the value: the gesture handlers kept writing
    // into the first holder after a commit, so later picks went nowhere); outside changes are copied in unless the
    // user is dragging
    val hsvaState = remember { mutableStateOf(Hsva.of(argb)) }
    var hsva by hsvaState
    var held by remember { mutableStateOf(false) }
    androidx.compose.runtime.LaunchedEffect(argb) { if (!held && hsvaState.value.argb() != argb) hsvaState.value = Hsva.of(argb) }
    val commit by androidx.compose.runtime.rememberUpdatedState(onCommit)
    val (src, lit, focused) = rememberHover()
    val shape = RoundedCornerShape(R.sm)
    val bring = remember { androidx.compose.foundation.relocation.BringIntoViewRequester() }
    androidx.compose.runtime.LaunchedEffect(open) { if (open) { kotlinx.coroutines.delay(60); runCatching { bring.bringIntoView() } } }
    Column(Modifier.width(236.dp).bringIntoViewRequester(bring), horizontalAlignment = Alignment.End) {
        Row(
            Modifier.height(CONTROL_H.dp).clip(shape).background(lerpColor(C.surfaceRaised, C.surfaceHover, lit), shape)
                .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else C.stroke, shape)
                .clickable(interactionSource = src, indication = null, enabled = enabled) { open = !open }
                .padding(start = 4.dp, end = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Checker(Modifier.size(22.dp).clip(RoundedCornerShape(R.xs)), Color(hsva.argb()))
            Spacer(Modifier.width(S.sm))
            BasicText(hex(hsva.argb(), alpha), style = textStyle(T.bodySm, C.text, FontWeight.Medium, tabular = true))
        }
        if (open) {
            Spacer(Modifier.height(6.dp))
            Column(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(R.md)).background(C.glassStrong, RoundedCornerShape(R.md))
                    .border(1.dp, C.rimStrong, RoundedCornerShape(R.md)).padding(10.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                // saturation (x) / value (y) square
                Box(Modifier.fillMaxWidth().height(130.dp).clip(RoundedCornerShape(R.xs))
                    .then(if (VcHarness.enabled) Modifier.onGloballyPositioned { VcHarness.bounds("color-sv", it.boundsInRoot()) } else Modifier)
                    .pointInput(
                        onPress = { x, y, w, h -> held = true; hsvaState.value = hsvaState.value.copy(s = (x / w).coerceIn(0f, 1f), v = 1f - (y / h).coerceIn(0f, 1f)) },
                        onMove = { x, y, w, h -> hsvaState.value = hsvaState.value.copy(s = (x / w).coerceIn(0f, 1f), v = 1f - (y / h).coerceIn(0f, 1f)) },
                        onRelease = { held = false; commit(hsvaState.value.argb()) },
                    )
                ) {
                    Canvas(Modifier.matchParentSize()) {
                        drawRect(Brush.horizontalGradient(listOf(Color.White, Color(java.awt.Color.HSBtoRGB(hsva.h, 1f, 1f) or 0xFF000000.toInt()))))
                        drawRect(Brush.verticalGradient(listOf(Color.Transparent, Color.Black)))
                        val p = Offset(hsva.s * size.width, (1f - hsva.v) * size.height)
                        drawCircle(Color.White, 6.dp.toPx(), p, style = Stroke(2.dp.toPx()))
                        drawCircle(Color.Black.copy(alpha = 0.5f), 7.5f.dp.toPx(), p, style = Stroke(1.dp.toPx()))
                    }
                }
                Bar(hsva.h, { held = true; hsvaState.value = hsvaState.value.copy(h = it) }, { held = false; commit(hsvaState.value.argb()) }) {
                    drawRect(Brush.horizontalGradient((0..6).map { Color(java.awt.Color.HSBtoRGB(it / 6f, 1f, 1f) or 0xFF000000.toInt()) }))
                }
                if (alpha) Bar(hsva.a, { held = true; hsvaState.value = hsvaState.value.copy(a = it) }, { held = false; commit(hsvaState.value.argb()) }) {
                    val c = Color(hsva.argb() or 0xFF000000.toInt())
                    drawChecker(this)
                    drawRect(Brush.horizontalGradient(listOf(c.copy(alpha = 0f), c)))
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    VcTextField(hex(hsva.argb(), alpha), width = 110.dp, tabular = true, onCommit = { s ->
                        parseHex(s, alpha)?.let { hsvaState.value = Hsva.of(it); commit(it) }
                    })
                    Spacer(Modifier.weight(1f))
                    if (chroma != null && onChroma != null) {
                        BasicText("Chroma", style = textStyle(T.caption, C.textMuted)); Spacer(Modifier.width(6.dp))
                        VcSwitch(chroma) { onChroma(it) }
                    }
                }
            }
        }
    }
}

private fun drawChecker(scope: androidx.compose.ui.graphics.drawscope.DrawScope) = with(scope) {
    val cell = 5.dp.toPx()
    var y = 0f; var row = 0
    while (y < size.height) {
        var x = 0f; var col = row % 2
        while (x < size.width) {
            drawRect(if (col % 2 == 0) Color(0xFF9AA0AA) else Color(0xFFDCDFE4), Offset(x, y), Size(cell, cell))
            x += cell; col++
        }
        y += cell; row++
    }
}

@Composable
private fun Checker(modifier: Modifier, color: Color) {
    Canvas(modifier) { drawChecker(this); drawRect(color) }
}

@Composable
private fun Bar(value: Float, onLive: (Float) -> Unit, onCommit: () -> Unit, paint: androidx.compose.ui.graphics.drawscope.DrawScope.() -> Unit) {
    Box(Modifier.fillMaxWidth().height(14.dp).clip(RoundedCornerShape(50))
        .pointInput(
            onPress = { x, _, w, _ -> onLive((x / w).coerceIn(0f, 1f)) },
            onMove = { x, _, w, _ -> onLive((x / w).coerceIn(0f, 1f)) },
            onRelease = { onCommit() },
        )
    ) {
        Canvas(Modifier.matchParentSize()) {
            paint()
            val x = value * size.width
            drawCircle(Color.White, size.height / 2f - 1.dp.toPx(), Offset(x.coerceIn(size.height / 2, size.width - size.height / 2), size.height / 2), style = Stroke(2.5f.dp.toPx()))
        }
    }
}

// ------------------------------------------------------------------------------------------------- keybind

/** Shows a binding; click to record (handled by [VcScreen]: next key/mouse button, Esc cancels, Backspace clears). */
@Composable
internal fun VcKeybind(label: String, recording: Boolean, conflict: Boolean, enabled: Boolean, onRecord: () -> Unit, onReset: (() -> Unit)?) {
    val (src, lit, focused) = rememberHover()
    val shape = RoundedCornerShape(R.sm)
    val pulse = if (recording) {
        val anim = remember { androidx.compose.animation.core.Animatable(0f) }
        LaunchedEffect(Unit) { anim.animateTo(1f, androidx.compose.animation.core.infiniteRepeatable(androidx.compose.animation.core.tween(900), androidx.compose.animation.core.RepeatMode.Reverse)) }
        anim.value
    } else 0f
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (conflict) { Icon(VcIcons.alert, C.warn, 15.dp); Spacer(Modifier.width(6.dp)) }
        Box(
            Modifier.widthIn(min = 120.dp).height(CONTROL_H.dp).clip(shape)
                .background(if (recording) C.accentSoft.copy(alpha = 0.25f + 0.25f * pulse) else lerpColor(C.surfaceRaised, C.surfaceHover, lit), shape)
                .border(if (focused || recording) 2.dp else 1.dp, if (recording) C.accent else if (focused) C.focus else if (conflict) C.warn.copy(alpha = 0.7f) else C.stroke, shape)
                .clickable(interactionSource = src, indication = null, enabled = enabled, onClick = onRecord)
                .padding(horizontal = 12.dp),
            contentAlignment = Alignment.Center,
        ) {
            BasicText(if (recording) "Press a key…" else label, style = textStyle(T.bodySm, if (recording) C.text else if (label == "None") C.textMuted else C.text, FontWeight.Medium), maxLines = 1)
        }
        if (onReset != null) {
            Spacer(Modifier.width(4.dp))
            IconTap(Icons.undo, "Reset", onReset)
        }
    }
}

@Composable
internal fun IconTap(icon: LineIcon, label: String, onClick: () -> Unit) {
    val (src, lit, focused) = rememberHover()
    Box(
        Modifier.size(26.dp).clip(CircleShape).background(C.surfaceHover.copy(alpha = 0.8f * lit), CircleShape)
            .then(if (focused) Modifier.border(2.dp, C.focus, CircleShape) else Modifier)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, lerpColor(C.textSecondary, C.text, lit), 14.dp) }
}

/** Two numbers (range options): "from – to". */
@Composable
internal fun VcRange(a: Float, b: Float, min: Float, max: Float, step: Float, whole: Boolean, enabled: Boolean, onCommit: (Float, Float) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        VcTextField(fmtNum(a, whole, step), width = 70.dp, enabled = enabled, tabular = true, onCommit = { s ->
            s.replace(',', '.').toFloatOrNull()?.let { onCommit(snap(it, min, b, step, whole), b) }
        })
        BasicText("  –  ", style = textStyle(T.bodySm, C.textMuted))
        VcTextField(fmtNum(b, whole, step), width = 70.dp, enabled = enabled, tabular = true, onCommit = { s ->
            s.replace(',', '.').toFloatOrNull()?.let { onCommit(a, snap(it, a, max, step, whole)) }
        })
    }
}

