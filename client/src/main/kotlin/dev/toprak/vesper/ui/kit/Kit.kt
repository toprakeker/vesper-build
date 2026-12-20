package dev.toprak.vesper.ui.kit

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.LineIcon
import dev.toprak.vesper.ui.StarMark
import dev.toprak.vesper.ui.cheapShadow
import dev.toprak.vesper.ui.coolEdge
import dev.toprak.vesper.ui.coolLayer
import dev.toprak.vesper.ui.floating
import dev.toprak.vesper.ui.focusHalo
import dev.toprak.vesper.ui.glass
import dev.toprak.vesper.ui.lerpColor
import dev.toprak.vesper.ui.textStyle
import org.polyfrost.compose.backend.PolyImageBitmap
import org.polyfrost.compose.render.PolyBitmap
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

/*
 * Shared building blocks for the Vesper sub-pages (Worlds, Servers, Settings, Create world). Same glass language as
 * the main menu (STYLE-NOTES §1 "Sub-pages"): top band with the wordmark and the page nav, a toolbar card (back,
 * title, search, ONE primary action, quiet secondaries), then the page body. Tokens only, no raw colours.
 */

/** The destinations a page's nav can switch to (Play = the main menu). */
enum class PageId(val label: String) { PLAY("Play"), WORLDS("Worlds"), SERVERS("Servers"), MODS("Mods"), SETTINGS("Settings") }

interface PageNav {
    /** Null hides the nav (pages opened over a world have nowhere to switch to). */
    val pages: List<PageId>?
    fun open(page: PageId)
}

/** The page scaffold: backdrop, top band, toolbar, body, and an overlay slot for dialogs. */
@Composable
fun PageScaffold(
    title: String,
    active: PageId?,
    nav: PageNav,
    onBack: () -> Unit,
    toolbar: @Composable RowScope.(compact: Boolean) -> Unit = {},
    overlay: @Composable BoxScope.() -> Unit = {},
    body: @Composable ColumnScope.(compact: Boolean) -> Unit,
) {
    val reduced = VesperConfig.reducedMotion
    val appear = remember { Animatable(0f) }
    LaunchedEffect(Unit) { appear.animateTo(1f, if (reduced) tween(150) else M.page()) }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val compact = maxWidth < 1100.dp || maxHeight < 640.dp
        val edge = if (compact) S.lg else S.xl
        val band = if (compact) 48.dp else 60.dp
        // calm, readable backdrop: tint + vignette in one radial gradient, a top shade for the band
        Canvas(Modifier.fillMaxSize()) {
            val w = size.width; val h = size.height
            drawRect(C.bgDeep.copy(alpha = 0.28f))
            drawRect(Brush.radialGradient(0f to coolLayer, 0.55f to coolLayer, 1f to coolEdge, center = Offset(w * 0.5f, h * 0.45f), radius = maxOf(w, h) * 0.75f))
            val topH = h * 0.2f
            drawRect(Brush.verticalGradient(0f to C.bgDeep.copy(alpha = 0.7f), 1f to Color.Transparent, startY = 0f, endY = topH),
                size = androidx.compose.ui.geometry.Size(w, topH))
        }
        // ultrawide: the page keeps a readable width, centred (2560x1080 stretched every settings row across the
        // whole screen, the label a metre away from its control)
        Column(Modifier.align(Alignment.TopCenter).widthIn(max = 1360.dp).fillMaxSize().padding(start = edge, end = edge, bottom = edge)) {
            // top band: wordmark | page nav | close
            Box(Modifier.fillMaxWidth().height(band)) {
                Row(Modifier.align(Alignment.CenterStart), verticalAlignment = Alignment.CenterVertically) {
                    StarMark(C.text, if (compact) 16.dp else 19.dp)
                    Spacer(Modifier.width(if (compact) 9.dp else 12.dp))
                    BasicText("VESPER", style = textStyle(if (compact) 14.sp else 17.sp, C.text, FontWeight.SemiBold, 0.16f, family = T.display))
                }
                val pages = nav.pages
                if (pages != null) Row(Modifier.align(Alignment.Center), horizontalArrangement = Arrangement.spacedBy(if (compact) 2.dp else 6.dp)) {
                    for (pg in pages) NavTab(pg.label, pg == active, compact) { if (pg != active) nav.open(pg) }
                }
            }
            // everything under the band arrives as one group: fade + short rise (STYLE-NOTES §10 "Page open")
            Column(Modifier.weight(1f).graphicsLayer { alpha = if (dev.toprak.vesper.dev.Probe.hidePanels) 0f else appear.value; translationY = if (reduced) 0f else (1f - appear.value) * 12.dp.toPx() }) {
                // toolbar card
                val shape = RoundedCornerShape(R.lg + 2.dp)
                Row(
                    Modifier.fillMaxWidth().height(if (compact) 52.dp else 62.dp)
                        .onGloballyPositioned { Harness.cardBounds("page-toolbar", it.boundsInRoot(), 1f) }
                        .cheapShadow(shape).glass(shape, 0f, false, shadow = false)
                        .padding(horizontal = if (compact) S.sm else S.md),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RoundIcon(PI.arrowLeft, "Back", compact, onBack, id = "page-back")
                    Spacer(Modifier.width(if (compact) S.sm else S.md))
                    BasicText(title, style = textStyle(if (compact) 18.sp else 22.sp, C.text, FontWeight.SemiBold, -0.01f, family = T.display), maxLines = 1)
                    Spacer(Modifier.width(if (compact) S.md else S.xl))
                    toolbar(compact)
                }
                Spacer(Modifier.height(if (compact) S.md else S.lg))
                Column(Modifier.weight(1f).fillMaxWidth()) { body(compact) }
            }
        }
        overlay()
    }
}

@Composable
private fun NavTab(label: String, active: Boolean, compact: Boolean, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val lit by animateFloatAsState(if (hovered || focused || active) 1f else 0f, M.hover())
    val under by animateFloatAsState(if (active) 1f else if (hovered || focused) 0.45f else 0f, M.hover())
    val density = LocalDensity.current.density
    Box(
        Modifier.clip(RoundedCornerShape(R.sm))
            .onGloballyPositioned { Harness.cardBounds("nav-$label", it.boundsInRoot(), density) }
            .then(if (focused) Modifier.border(2.dp, C.focus, RoundedCornerShape(R.sm)) else Modifier)
            .clickable(interactionSource = source, indication = null, onClick = onClick)
            .padding(horizontal = if (compact) 8.dp else 12.dp, vertical = if (compact) 8.dp else 10.dp),
    ) {
        BasicText(label, style = textStyle(if (compact) 12.sp else 14.sp, lerpColor(C.textMuted, C.text, lit), FontWeight.Medium, family = T.display))
        Box(
            Modifier.align(Alignment.BottomStart).offset(y = if (compact) 7.dp else 8.dp)
                .width(if (compact) 18.dp else 22.dp).height(2.5.dp)
                .graphicsLayer { scaleX = under; alpha = under; transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0f, 0.5f) }
                .background(if (active) C.accent else C.textMuted, RoundedCornerShape(50)),
        )
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Buttons

enum class Kind { PRIMARY, SECONDARY, GHOST, DANGER }

/**
 * One button for every page: PRIMARY = the electric-blue action (one per view), SECONDARY = outline on glass,
 * GHOST = text + icon only, DANGER = red outline that fills on hover (only where something is destroyed).
 */
@Composable
fun VButton(
    label: String, onClick: () -> Unit, kind: Kind = Kind.SECONDARY, icon: LineIcon? = null, compact: Boolean = false,
    enabled: Boolean = true, modifier: Modifier = Modifier, id: String? = null, fill: Boolean = false,
) {
    ForgetOnDispose(id ?: "btn-$label")
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val pressed by source.collectIsPressedAsState()
    val lit by animateFloatAsState(if ((hovered || focused) && enabled) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed && enabled) M.PRESS_SCALE else 1f, M.press())
    val shape = RoundedCornerShape(R.md)
    val density = LocalDensity.current.density
    val (bg, rim, fg) = when (kind) {
        Kind.PRIMARY -> Triple(lerpColor(C.accent, C.accentHover, lit), Color.White.copy(alpha = 0.16f), C.onAccent)
        Kind.SECONDARY -> Triple(Color.White.copy(alpha = 0.04f + 0.08f * lit), lerpColor(C.rimStrong, Color.White.copy(alpha = 0.35f), lit), C.text)
        Kind.GHOST -> Triple(Color.White.copy(alpha = 0.07f * lit), Color.Transparent, lerpColor(C.textSecondary, C.text, lit))
        Kind.DANGER -> Triple(C.danger.copy(alpha = 0.10f + 0.75f * lit), C.danger.copy(alpha = 0.6f + 0.4f * lit), lerpColor(C.danger, Color.White, lit))
    }
    Row(
        modifier
            .graphicsLayer { scaleX = press; scaleY = press; alpha = if (enabled) 1f else 0.4f }
            .onGloballyPositioned { Harness.cardBounds(id ?: "btn-$label", it.boundsInRoot(), density) }
            .height(if (compact) 32.dp else 38.dp)
            .then(if (fill) Modifier.fillMaxWidth() else Modifier)
            .then(if (kind == Kind.PRIMARY || kind == Kind.DANGER) Modifier.focusHalo(shape, focused) else Modifier)
            .clip(shape)
            .background(bg, shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) (if (kind == Kind.PRIMARY) Color.White else C.focus) else rim, shape)
            .clickable(enabled = enabled, interactionSource = source, indication = null, onClick = onClick)
            .padding(horizontal = if (compact) 10.dp else 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        if (icon != null) {
            Icon(icon, fg, if (compact) 14.dp else 16.dp, filled = icon === Icons.playSolid)
            Spacer(Modifier.width(if (compact) 6.dp else 8.dp))
        }
        BasicText(label, style = textStyle(if (compact) 12.sp else 13.5.sp, fg, if (kind == Kind.PRIMARY) FontWeight.SemiBold else FontWeight.Medium, family = T.display), maxLines = 1, overflow = TextOverflow.Ellipsis)
        // optical centring of the play triangle (see PrimaryButton): with it, Join server / Play sat ~3 px right of
        // centre at 1080p; a trailing gap of twice the shift pulls the centred group back
        if (icon === Icons.playSolid) Spacer(Modifier.width(3.dp))
    }
}

/** Round icon-only button with a hover label (icon-only controls still say what they do). */
@Composable
fun RoundIcon(icon: LineIcon, label: String, compact: Boolean, onClick: () -> Unit, enabled: Boolean = true, id: String? = null, active: Boolean = false) {
    ForgetOnDispose(id ?: "icon-$label")
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val pressed by source.collectIsPressedAsState()
    val lit by animateFloatAsState(if ((hovered || focused || active) && enabled) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed) M.PRESS_SCALE else 1f, M.press())
    // 38 dp like the search field and buttons next to it in the toolbar (36 dp left the circles 3 px short at 1080p)
    val d = if (compact) 32.dp else 38.dp
    val density = LocalDensity.current.density
    Box(contentAlignment = Alignment.TopCenter) {
        Box(
            Modifier.size(d)
                .onGloballyPositioned { Harness.cardBounds(id ?: "icon-$label", it.boundsInRoot(), density) }
                .graphicsLayer { scaleX = press; scaleY = press; alpha = if (enabled) 1f else 0.35f }
                .clip(CircleShape)
                .background(Color.White.copy(alpha = 0.09f * lit), CircleShape)
                .then(if (focused) Modifier.border(2.dp, C.focus, CircleShape) else Modifier)
                .clickable(enabled = enabled, interactionSource = source, indication = null, onClick = onClick),
            contentAlignment = Alignment.Center,
        ) { Icon(icon, lerpColor(C.textMuted, C.text, lit), if (compact) 16.dp else 18.dp) }
        if (hovered) Box(
            Modifier.floating().offset(y = d + 6.dp)
                .background(C.glassStrong, RoundedCornerShape(R.sm)).border(1.dp, C.rim, RoundedCornerShape(R.sm))
                .padding(horizontal = S.sm, vertical = 4.dp),
        ) { BasicText(label, style = textStyle(T.caption, C.text, FontWeight.Medium), maxLines = 1, softWrap = false) }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Inputs

/** Search box: leading glass, magnifier, clear button; [id] reports its bounds to the test harness. */
@Composable
fun SearchField(value: String, onValue: (String) -> Unit, placeholder: String, compact: Boolean, modifier: Modifier = Modifier, id: String? = null) {
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val hovered by source.collectIsHoveredAsState()
    val shape = RoundedCornerShape(R.md)
    val density = LocalDensity.current.density
    Row(
        modifier.height(if (compact) 32.dp else 38.dp)
            .then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds(id, it.boundsInRoot(), density) } else Modifier)
            .background(C.bgDeep.copy(alpha = if (focused) 0.6f else 0.42f), shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else if (hovered) C.rimStrong else C.rim, shape)
            .padding(horizontal = if (compact) 10.dp else 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(PI.search, C.textMuted, if (compact) 14.dp else 16.dp)
        Spacer(Modifier.width(8.dp))
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
            if (value.isEmpty()) BasicText(placeholder, style = textStyle(if (compact) 12.sp else 13.5.sp, C.textFaint), maxLines = 1)
            BasicTextField(
                value, onValue, Modifier.fillMaxWidth(), singleLine = true, interactionSource = source,
                textStyle = textStyle(if (compact) 12.sp else 13.5.sp, C.text), cursorBrush = SolidColor(C.focus),
            )
        }
        if (value.isNotEmpty()) Box(Modifier.size(20.dp).clip(CircleShape).clickable { onValue("") }, contentAlignment = Alignment.Center) {
            Icon(PI.x, C.textMuted, 12.dp)
        }
    }
}

/** Labelled form field (dialogs: server name/address, world name, seed). */
@Composable
fun FormField(
    label: String, value: String, onValue: (String) -> Unit, placeholder: String = "", hint: String? = null, error: String? = null,
    compact: Boolean = false, focus: FocusRequester? = null, onSubmit: (() -> Unit)? = null, modifier: Modifier = Modifier, id: String? = null,
) {
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val shape = RoundedCornerShape(R.md)
    val density = LocalDensity.current.density
    Column(modifier) {
        BasicText(label, style = textStyle(T.caption, C.textSecondary, FontWeight.Medium))
        Spacer(Modifier.height(6.dp))
        Box(
            Modifier.fillMaxWidth().height(if (compact) 34.dp else 40.dp)
                .then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds(id, it.boundsInRoot(), density) } else Modifier)
                .background(C.bgDeep.copy(alpha = if (focused) 0.62f else 0.45f), shape)
                .border(if (focused) 2.dp else 1.dp, if (error != null) C.danger else if (focused) C.focus else C.rimStrong, shape)
                .padding(horizontal = 12.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            if (value.isEmpty() && placeholder.isNotEmpty()) BasicText(placeholder, style = textStyle(T.body, C.textFaint), maxLines = 1)
            BasicTextField(
                value, onValue,
                Modifier.fillMaxWidth().then(if (focus != null) Modifier.focusRequester(focus) else Modifier)
                    .onKeyEvent { e -> if (onSubmit != null && e.type == KeyEventType.KeyDown && (e.key == Key.Enter || e.key == Key.NumPadEnter)) { onSubmit(); true } else false },
                singleLine = true, interactionSource = source,
                textStyle = textStyle(T.body, C.text), cursorBrush = SolidColor(C.focus),
            )
        }
        val note = error ?: hint
        if (note != null) {
            Spacer(Modifier.height(4.dp))
            BasicText(note, style = textStyle(11.5.sp, if (error != null) C.danger else C.textMuted), maxLines = 2)
        }
    }
}

/** Test-only: drop a control's reported bounds when it leaves the composition (no-op unless a harness runs). */
@Composable
internal fun ForgetOnDispose(id: String?) {
    if (id == null || !dev.toprak.vesper.dev.Probe.on) return
    androidx.compose.runtime.DisposableEffect(id) { onDispose { Harness.forget(id) } }
}

/** On/off switch: the knob travels on the hover spring; the track fills with the accent when on. */
@Composable
fun Toggle(checked: Boolean, onChange: (Boolean) -> Unit, enabled: Boolean = true, id: String? = null) {
    ForgetOnDispose(id)
    if (id != null) dev.toprak.vesper.dev.Probe.visual(id, checked)
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val hovered by source.collectIsHoveredAsState()
    val on by animateFloatAsState(if (checked) 1f else 0f, M.page())
    val density = LocalDensity.current.density
    Box(
        Modifier.size(42.dp, 24.dp)
            .then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds(id, it.boundsInRoot(), density) } else Modifier)
            .graphicsLayer { alpha = if (enabled) 1f else 0.4f }
            .clip(RoundedCornerShape(50))
            .background(lerpColor(Color.White.copy(alpha = if (hovered) 0.16f else 0.11f), C.accent, on), RoundedCornerShape(50))
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(C.rimStrong, C.accentHover, on), RoundedCornerShape(50))
            .clickable(enabled = enabled, interactionSource = source, indication = null) { onChange(!checked) },
    ) {
        Box(
            Modifier.padding(3.dp).size(18.dp)
                .graphicsLayer { translationX = on * 18.dp.toPx() }
                .background(Color.White, CircleShape),
        )
    }
}

/**
 * Slider 0..1: press jumps there, then the thumb follows the pointer 1:1 (Apple §1-2) until release; arrows and
 * Home/End step from the keyboard, the wheel steps it while it has focus. [onChange] fires continuously, [onCommit]
 * once on release / per key (save, apply heavy options). The value shown while dragging is held locally, so the
 * thumb never waits for the owner to recompose.
 */
@Composable
fun SliderBar(value: Float, onChange: (Float) -> Unit, onCommit: () -> Unit, step: Float = 0.05f, modifier: Modifier = Modifier, enabled: Boolean = true, id: String? = null,
              snapTo: ((Float) -> Float)? = null) {
    ForgetOnDispose(id)
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val hovered by source.collectIsHoveredAsState()
    var live by remember { mutableStateOf<Float?>(null) }
    val thumb by animateFloatAsState(if (live != null || focused || hovered) 1f else 0f, M.hover())
    val density = LocalDensity.current.density
    val focus = remember { FocusRequester() }
    val shown = (live ?: value).coerceIn(0f, 1f)
    // one key press / wheel notch = at least one real value: a coarse option (8 biome-blend steps) would otherwise
    // round a 5% step straight back to where it was
    fun nudge(d: Float) {
        var t = shown
        val from = snapTo?.invoke(shown) ?: shown
        for (i in 0 until 200) {
            t = (t + d).coerceIn(0f, 1f)
            if (snapTo == null || snapTo(t) != from || t <= 0f || t >= 1f) break
        }
        onChange(snapTo?.invoke(t) ?: t); onCommit()
    }
    BoxWithConstraints(
        modifier.height(26.dp)
            .then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds(id, it.boundsInRoot(), density) } else Modifier)
            .graphicsLayer { alpha = if (enabled) 1f else 0.4f }
            .focusRequester(focus)
            .focusable(enabled, interactionSource = source)
            .hoverable(source, enabled)
            .onKeyEvent { e ->
                if (!enabled || e.type != KeyEventType.KeyDown) return@onKeyEvent false
                when (e.key) {
                    Key.DirectionLeft, Key.DirectionDown -> nudge(-step)
                    Key.DirectionRight, Key.DirectionUp -> nudge(step)
                    Key.MoveHome -> { onChange(0f); onCommit() }
                    Key.MoveEnd -> { onChange(1f); onCommit() }
                    else -> return@onKeyEvent false
                }
                true
            }
            .sliderInput(
                enabled,
                onPress = { x, w -> runCatching { focus.requestFocus() }; live = (x / w).coerceIn(0f, 1f); onChange(live!!) },
                onMove = { x, w -> live = (x / w).coerceIn(0f, 1f); onChange(live!!) },
                onRelease = { if (live != null) { live = null; onCommit() } },
                wheelActive = { focused },
                onWheel = { n -> nudge(step * n) },
            ),
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(Modifier.fillMaxWidth().height(5.dp).background(Color.White.copy(alpha = 0.12f), RoundedCornerShape(50)))
        Box(Modifier.fillMaxWidth(shown).height(5.dp).background(Brush.horizontalGradient(listOf(C.accent, C.accentHover)), RoundedCornerShape(50)))
        val k = (14 + 4 * thumb).dp
        Box(
            Modifier.offset(x = (maxWidth - k) * shown).size(k)
                .background(Color.White, CircleShape)
                .border(if (focused) 2.dp else 0.dp, if (focused) C.focus else Color.Transparent, CircleShape),
        )
    }
}

/** Pick one of a few labels: a segmented pill row (the pill slides) when it fits, otherwise a ‹ value › stepper. */
@Composable
fun Choice(labels: List<String>, selected: Int, onSelect: (Int) -> Unit, compact: Boolean, modifier: Modifier = Modifier, maxSegments: Int = 4, id: String? = null) {
    ForgetOnDispose(id)
    if (id != null) for (i in labels.indices) ForgetOnDispose("$id-$i")
    val fits = labels.size in 2..maxSegments && labels.all { it.length <= 14 }
    if (fits) Segments(labels, selected, onSelect, compact, modifier, id) else Stepper(labels, selected, onSelect, compact, modifier, id)
}

@Composable
fun Segments(labels: List<String>, selected: Int, onSelect: (Int) -> Unit, compact: Boolean, modifier: Modifier = Modifier, id: String? = null) {
    val shape = RoundedCornerShape(R.md)
    val pos by animateFloatAsState(selected.toFloat(), if (VesperConfig.reducedMotion) tween(120) else M.page())
    val density = LocalDensity.current.density
    BoxWithConstraints(
        modifier.height(if (compact) 30.dp else 34.dp)
            .background(C.bgDeep.copy(alpha = 0.45f), shape).border(1.dp, C.rim, shape).padding(3.dp),
    ) {
        val segW = maxWidth / labels.size
        if (selected >= 0) Box(
            Modifier.width(segW).fillMaxHeight()
                .graphicsLayer { translationX = pos * segW.toPx() }
                .background(Color.White.copy(alpha = 0.14f), RoundedCornerShape(R.md - 3.dp))
                .border(1.dp, Color.White.copy(alpha = 0.10f), RoundedCornerShape(R.md - 3.dp)),
        )
        Row(Modifier.matchParentSize()) {
            labels.forEachIndexed { i, label ->
                val source = remember { MutableInteractionSource() }
                val hovered by source.collectIsHoveredAsState()
                val focused by source.collectIsFocusedAsState()
                val on = 1f - kotlin.math.abs(pos - i).coerceIn(0f, 1f)
                Box(
                    Modifier.weight(1f).fillMaxHeight().clip(RoundedCornerShape(R.md - 3.dp))
                        .then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds("$id-$i", it.boundsInRoot(), density) } else Modifier)
                        .then(if (focused) Modifier.border(2.dp, C.focus, RoundedCornerShape(R.md - 3.dp)) else Modifier)
                        .clickable(interactionSource = source, indication = null) { onSelect(i) },
                    contentAlignment = Alignment.Center,
                ) {
                    BasicText(label, style = textStyle(if (compact) 11.5.sp else 12.5.sp,
                        lerpColor(if (hovered) C.text else C.textMuted, C.text, on), if (on > 0.5f) FontWeight.SemiBold else FontWeight.Medium, family = T.display),
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

@Composable
fun Stepper(labels: List<String>, selected: Int, onSelect: (Int) -> Unit, compact: Boolean, modifier: Modifier = Modifier, id: String? = null) {
    val shape = RoundedCornerShape(R.md)
    val n = labels.size.coerceAtLeast(1)
    val density = LocalDensity.current.density
    Row(
        modifier.height(if (compact) 30.dp else 34.dp)
            .then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds(id, it.boundsInRoot(), density) } else Modifier)
            .background(C.bgDeep.copy(alpha = 0.45f), shape).border(1.dp, C.rim, shape),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        StepArrow(PI.chevronLeft, "Previous") { onSelect((selected - 1 + n) % n) }
        BasicText(labels.getOrElse(selected) { "–" }, Modifier.weight(1f),
            style = textStyle(if (compact) 12.sp else 13.sp, C.text, FontWeight.Medium, family = T.display).copy(textAlign = androidx.compose.ui.text.style.TextAlign.Center),
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        StepArrow(Icons.chevronRight, "Next") { onSelect((selected + 1) % n) }
    }
}

@Composable
private fun StepArrow(icon: LineIcon, label: String, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    Box(
        Modifier.fillMaxHeight().width(30.dp).clip(RoundedCornerShape(R.sm))
            .background(Color.White.copy(alpha = if (hovered) 0.08f else 0f))
            .then(if (focused) Modifier.border(2.dp, C.focus, RoundedCornerShape(R.sm)) else Modifier)
            .clickable(interactionSource = source, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, if (hovered) C.text else C.textMuted, 14.dp) }
}

/** Text tabs with the accent underline (All / Recent, Game / World / More). */
@Composable
fun UnderlineTabs(labels: List<String>, selected: Int, onSelect: (Int) -> Unit, compact: Boolean, id: String? = null) {
    val density = LocalDensity.current.density
    Row(horizontalArrangement = Arrangement.spacedBy(if (compact) 4.dp else 8.dp)) {
        labels.forEachIndexed { i, label ->
            val source = remember { MutableInteractionSource() }
            val hovered by source.collectIsHoveredAsState()
            val focused by source.collectIsFocusedAsState()
            val active = i == selected
            val lit by animateFloatAsState(if (hovered || focused || active) 1f else 0f, M.hover())
            val under by animateFloatAsState(if (active) 1f else 0f, M.page())
            // the label is centred in the tab and the underline hangs in its bottom padding (like the page nav): as a
            // Column item it pushed the label ~4 px above the toolbar's centre line (Create world, 854x480)
            Box(
                Modifier.clip(RoundedCornerShape(R.sm))
                    .then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds("$id-$i", it.boundsInRoot(), density) } else Modifier)
                    .then(if (focused) Modifier.border(2.dp, C.focus, RoundedCornerShape(R.sm)) else Modifier)
                    .clickable(interactionSource = source, indication = null) { onSelect(i) }
                    .padding(horizontal = 10.dp, vertical = 8.dp),
            ) {
                BasicText(label, style = textStyle(if (compact) 13.sp else 15.sp, lerpColor(C.textMuted, C.text, lit), if (active) FontWeight.SemiBold else FontWeight.Medium, family = T.display))
                Box(Modifier.align(Alignment.BottomStart).offset(y = 6.dp).width(22.dp).height(2.5.dp)
                    .graphicsLayer { scaleX = under; alpha = under; transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0f, 0.5f) }
                    .background(C.accent, RoundedCornerShape(50)))
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Surfaces

/** Big glass panel (lists, detail column). */
@Composable
fun Panel(modifier: Modifier = Modifier, padding: Dp = S.lg, id: String? = null, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(R.xl)
    Column(modifier.then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds(id, it.boundsInRoot(), 1f) } else Modifier).cheapShadow(shape).glass(shape, 0f, false, shadow = false).padding(padding), content = content)
}

/** Small uppercase section header (tracked caps are allowed for small headers only, STYLE-NOTES §5). */
@Composable
fun SectionHeader(text: String, modifier: Modifier = Modifier, trailing: (@Composable () -> Unit)? = null) {
    Row(modifier.fillMaxWidth().padding(top = 4.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        BasicText(text.uppercase(), Modifier.weight(1f), style = textStyle(11.sp, C.textMuted, FontWeight.SemiBold, T.capsTracking))
        trailing?.invoke()
    }
}

/** Centred empty state: line glyph, one sentence, one action. */
@Composable
fun EmptyState(icon: LineIcon, title: String, body: String, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    Column(modifier.fillMaxWidth().padding(S.xxl), horizontalAlignment = Alignment.CenterHorizontally) {
        Icon(icon, C.textMuted, 44.dp, stroke = 1.5f)
        Spacer(Modifier.height(S.md))
        BasicText(title, style = textStyle(T.bodyLg, C.text, FontWeight.SemiBold, family = T.display))
        Spacer(Modifier.height(4.dp))
        BasicText(body, style = textStyle(T.bodySm, C.textMuted).copy(textAlign = androidx.compose.ui.text.style.TextAlign.Center))
        if (action != null) { Spacer(Modifier.height(S.lg)); action() }
    }
}

/**
 * Modal dialog: dims the page (focus by dimming, Apple §12), centred glass card. Esc / the scrim dismiss it.
 * The card rises 10 dp and scales 0.96 -> 1 on the page spring.
 */
@Composable
fun BoxScope.Dialog(onDismiss: () -> Unit, width: Dp = 460.dp, content: @Composable ColumnScope.() -> Unit) {
    val appear = remember { Animatable(0f) }
    val reduced = VesperConfig.reducedMotion
    LaunchedEffect(Unit) { appear.animateTo(1f, if (reduced) tween(120) else M.page()) }
    Box(
        Modifier.matchParentSize().background(C.bgDeep.copy(alpha = 0.7f * appear.value))
            .pointerInput(Unit) { detectTapGestures { onDismiss() } }
            .onKeyEvent { e -> if (e.type == KeyEventType.KeyDown && e.key == Key.Escape) { onDismiss(); true } else false },
    )
    val shape = RoundedCornerShape(R.xl + 4.dp)
    Column(
        Modifier.align(Alignment.Center).widthIn(max = width).fillMaxWidth(0.92f)
            .graphicsLayer {
                alpha = appear.value
                val s = if (reduced) 1f else 0.96f + 0.04f * appear.value; scaleX = s; scaleY = s
                translationY = if (reduced) 0f else (1f - appear.value) * 10.dp.toPx()
            }
            .onGloballyPositioned { Harness.cardBounds("dialog-card", it.boundsInRoot(), 1f) }
            .cheapShadow(shape)
            .background(C.surfaceRaised, shape).border(1.dp, C.rimStrong, shape)
            .pointerInput(Unit) { detectTapGestures { } } // clicks inside never reach the scrim
            .padding(S.xl),
        content = content,
    )
}

@Composable
fun BoxScope.ConfirmDialog(
    title: String, body: String, confirm: String, danger: Boolean, onConfirm: () -> Unit, onDismiss: () -> Unit,
) {
    Dialog(onDismiss) {
        BasicText(title, style = textStyle(T.title, C.text, FontWeight.SemiBold, family = T.display))
        Spacer(Modifier.height(S.sm))
        BasicText(body, style = textStyle(T.body, C.textSecondary, lineHeight = 1.45f))
        Spacer(Modifier.height(S.xl))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            VButton("Cancel", onDismiss, Kind.GHOST, id = "dialog-cancel")
            Spacer(Modifier.width(S.sm))
            VButton(confirm, onConfirm, if (danger) Kind.DANGER else Kind.PRIMARY, id = "dialog-confirm")
        }
    }
}

/**
 * Scroll edge effect (Apple §12): a short fade where the list continues under the panel's edge, instead of a hard
 * cut that reads as clipped content. Put it in the same Box as the list.
 */
@Composable
fun BoxScope.ScrollFades(state: androidx.compose.foundation.lazy.LazyListState) {
    val tint = C.glass
    if (state.canScrollForward) Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(36.dp)
        .background(Brush.verticalGradient(listOf(Color.Transparent, tint.copy(alpha = 0.95f)))))
    if (state.canScrollBackward) Box(Modifier.align(Alignment.TopCenter).fillMaxWidth().height(24.dp)
        .background(Brush.verticalGradient(listOf(tint.copy(alpha = 0.9f), Color.Transparent))))
}

/**
 * A thin scroll thumb on the right edge while a list can scroll (small windows: rows cut at the panel's bottom
 * edge with nothing saying there is more). Drawn only; the wheel and drag keep doing the scrolling.
 */
fun Modifier.scrollThumb(state: androidx.compose.foundation.ScrollState): Modifier = this.drawWithContent {
    drawContent()
    val max = state.maxValue
    if (max <= 0 || max == Int.MAX_VALUE) return@drawWithContent
    val h = size.height
    val thumb = (h * h / (h + max)).coerceAtLeast(24.dp.toPx())
    val y = (h - thumb) * state.value / max
    drawRoundRect(Color.White.copy(alpha = 0.22f), androidx.compose.ui.geometry.Offset(size.width - 4.dp.toPx(), y),
        androidx.compose.ui.geometry.Size(3.dp.toPx(), thumb), androidx.compose.ui.geometry.CornerRadius(2.dp.toPx()))
}

/** The same for a lazy list (thumb from the visible item range). */
fun Modifier.scrollThumb(state: androidx.compose.foundation.lazy.LazyListState): Modifier = this.drawWithContent {
    drawContent()
    val info = state.layoutInfo
    val total = info.totalItemsCount
    val visible = info.visibleItemsInfo
    if (total == 0 || visible.isEmpty() || (!state.canScrollForward && !state.canScrollBackward)) return@drawWithContent
    val h = size.height
    val frac = (visible.size.toFloat() / total).coerceIn(0.08f, 1f)
    val thumb = (h * frac).coerceAtLeast(24.dp.toPx())
    val first = visible.first().index.toFloat()
    val pos = (first / (total - visible.size).coerceAtLeast(1)).coerceIn(0f, 1f)
    drawRoundRect(Color.White.copy(alpha = 0.22f), androidx.compose.ui.geometry.Offset(size.width - 4.dp.toPx(), (h - thumb) * pos),
        androidx.compose.ui.geometry.Size(3.dp.toPx(), thumb), androidx.compose.ui.geometry.CornerRadius(2.dp.toPx()))
}

/** Small status chip: dot + label. */
@Composable
fun Chip(label: String, color: Color = C.textMuted, dot: Color? = null) {
    Row(
        Modifier.height(22.dp).background(Color.White.copy(alpha = 0.06f), RoundedCornerShape(50)).border(1.dp, C.rim, RoundedCornerShape(50))
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (dot != null) { Box(Modifier.size(6.dp).background(dot, CircleShape)); Spacer(Modifier.width(5.dp)) }
        BasicText(label, style = textStyle(11.sp, color, FontWeight.Medium, tabular = true), maxLines = 1)
    }
}

/** PNG / any ImageIO image to a Compose bitmap (world icons, server favicons); null if it doesn't decode. */
fun decodeImage(bytes: ByteArray): ImageBitmap? = runCatching {
    runCatching { PolyBitmap.registerImageReaders() }
    val src = javax.imageio.ImageIO.read(java.io.ByteArrayInputStream(bytes)) ?: return null
    val dst = java.awt.image.BufferedImage(src.width, src.height, java.awt.image.BufferedImage.TYPE_INT_ARGB)
    val g = dst.createGraphics(); g.drawImage(src, 0, 0, null); g.dispose()
    PolyImageBitmap(PolyBitmap.fromAwt(dst)) as ImageBitmap
}.getOrNull()

/** Text from the game's data (server names, MOTDs, world names) without legacy § formatting codes, which a
 *  Compose text would print literally ("§6§lGolden"). */
fun plain(s: String?): String = s?.let { net.minecraft.ChatFormatting.stripFormatting(it) ?: it }.orEmpty()

/** "3 min ago", "Yesterday", "12 Mar 2026". */
fun relativeTime(epochMs: Long, now: Long = System.currentTimeMillis()): String {
    if (epochMs <= 0L) return "Never"
    val d = (now - epochMs) / 1000
    return when {
        d < 60 -> "Just now"
        d < 3600 -> "${d / 60} min ago"
        d < 86_400 -> "${d / 3600} h ago"
        d < 2 * 86_400 -> "Yesterday"
        d < 7 * 86_400 -> "${d / 86_400} days ago"
        else -> java.time.format.DateTimeFormatter.ofPattern("d MMM yyyy", java.util.Locale.ENGLISH)
            .format(java.time.Instant.ofEpochMilli(epochMs).atZone(java.time.ZoneId.systemDefault()))
    }
}

fun humanBytes(b: Long): String = when {
    b < 0 -> "…"
    b < 1024 -> "$b B"
    b < 1024L * 1024 -> "${b / 1024} KB"
    b < 1024L * 1024 * 1024 -> String.format(java.util.Locale.ROOT, "%.1f MB", b / 1048576.0)
    else -> String.format(java.util.Locale.ROOT, "%.2f GB", b / 1073741824.0)
}
