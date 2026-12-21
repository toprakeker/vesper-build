package dev.toprak.vesper.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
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
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.net.NetworkCard
import dev.toprak.vesper.net.NetworkCards
import dev.toprak.vesper.net.NetworkStatus
import dev.toprak.vesper.net.PingState
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import net.minecraft.ChatFormatting
import net.minecraft.client.Minecraft
import net.minecraft.world.item.Items
import org.polyfrost.compose.minecraft.mc.McItemIcon
import org.polyfrost.compose.minecraft.mc.McPlayerFace
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

interface MenuActions {
    fun singleplayer()
    fun multiplayer()
    fun settings()
    fun quit()
    fun classic()
    val hasOther: Boolean get() = false
    fun other() {}
    val hasMods: Boolean
    fun mods()
    fun join(card: NetworkCard)
    fun createWorld()
    fun continueWorld(id: String)
}

/** The most recently played singleplayer world (folder name + its display name) and how many there are. */
private class Worlds(val count: Int, val last: String?, val title: String? = null, val playedAt: Long = 0L)

private fun readWorlds(mc: Minecraft): Worlds = runCatching {
    val dirs = java.io.File(mc.gameDirectory, "saves").listFiles { f -> f.isDirectory && java.io.File(f, "level.dat").exists() }
        ?: emptyArray()
    Worlds(dirs.size, dirs.maxByOrNull { java.io.File(it, "level.dat").lastModified() }?.name)
}.getOrDefault(Worlds(0, null))

/** Staggered entrance: progress 0 -> 1 per group, started once the loading overlay is gone. */
internal class Entrance(count: Int) { val items = List(count) { Animatable(0f) } }

/** The play card's two sides. Singleplayer first: its one action (Continue) is the most common thing to do. */
private enum class Mode { WORLDS, NETWORK }

/** How many servers the vanilla server list has (servers.dat). Read once per menu. */
private fun readServerCount(mc: Minecraft): Int = runCatching {
    net.minecraft.client.multiplayer.ServerList(mc).apply { load() }.size()
}.getOrDefault(0)

@Composable
fun VesperMenu(actions: MenuActions, mc: Minecraft) {
    val reduced = VesperConfig.reducedMotion
    val slow = Harness.animationScale
    // 0 veil, 1 top band, 2 hero, 3 play card, 4 music, 5 footer
    val entrance = remember { Entrance(6) }
    LaunchedEffect(Unit) {
        // wait for the resource-reload overlay to finish so the entrance is actually seen
        while (mc.overlay != null) withFrameNanos { }
        Harness.entranceStarted()
        fun at(i: Int, delayMs: Long) = launch {
            delay((delayMs * slow).toLong())
            entrance.items[i].animateTo(1f, if (reduced) tween((180 * slow).toInt()) else M.page())
        }
        // STYLE-NOTES §10: the world settles first, then the shell arrives as short staggered group fades:
        // nav first, the player steps in, then the two bottom cards side by side, the footer last.
        entrance.items[0].let { launch { it.animateTo(1f, tween((420 * slow).toInt())) } }
        at(1, 120); at(2, 160); at(3, 220); at(4, 260); at(5, 380)
    }
    fun p(i: Int) = entrance.items[i].value

    // One toast per session when the network first answers; the play card keeps the live status.
    val netState = NetworkStatus.states[NetworkCards.NETWORK]
    LaunchedEffect(netState is PingState.Checking || netState == null) {
        if (VesperToasts.networkAnnounced) return@LaunchedEffect
        when (val s = netState) {
            is PingState.Online -> {
                delay((900 * slow).toLong()); VesperToasts.networkAnnounced = true
                VesperToasts.show("Toprak Network is up",
                    "${players(s.online)} online${s.latencyMs?.let { " · $it ms" } ?: ""}. Multiplayer has the quick join.",
                    VesperToasts.Kind.OK)
            }
            // "no answer" is already said by the play card: a second copy would only be noise
            else -> {}
        }
    }

    // first launch: one hint where every mod's settings live (replaces OneConfig's "open OneConfig" toast)
    LaunchedEffect(Unit) {
        if (!dev.toprak.vesper.vconfig.OcHooks.firstLaunchHint) return@LaunchedEffect
        while (mc.overlay != null) withFrameNanos { }
        delay((1400 * slow).toLong())
        dev.toprak.vesper.vconfig.OcHooks.firstLaunchHint = false
        VesperToasts.show("Mod settings", "Press ${dev.toprak.vesper.vconfig.OcHooks.keyName()} or open Mods for every mod's settings and the HUD editor.", VesperToasts.Kind.INFO, 9000)
    }

    // Pointer-driven parallax for the decorative layers only (interactive items never move under the cursor).
    var pointer by remember { mutableStateOf(Offset.Zero) }
    var pointerPx by remember { mutableStateOf<Offset?>(null) }
    val parallaxOn = !reduced && VesperConfig.parallax
    val px by animateFloatAsState(if (parallaxOn) pointer.x else 0f, M.parallax())
    val py by animateFloatAsState(if (parallaxOn) pointer.y else 0f, M.parallax())

    val focusManager = LocalFocusManager.current
    val primary = remember { FocusRequester() }
    // The root holds focus while nothing is selected, so the first arrow/Tab key lands on the primary action
    // (Compose only routes key events to focused nodes and their parents).
    val rootFocus = remember { FocusRequester() }
    var rootFocused by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { runCatching { rootFocus.requestFocus() } }

    var worlds by remember { mutableStateOf(readWorlds(mc)) }
    // the folder scan above is instant; the world's own name (level.dat, may differ from the folder after a rename
    // or for non-ASCII names) and its last-played time arrive from the game's summary loader a moment later
    LaunchedEffect(Unit) {
        if (worlds.last == null) return@LaunchedEffect
        runCatching {
            val src = mc.levelSource
            src.loadLevelSummaries(src.findLevelCandidates()).thenAcceptAsync({ list ->
                val s = list.maxByOrNull { it.lastPlayed } ?: return@thenAcceptAsync
                worlds = Worlds(list.size, s.levelId, dev.toprak.vesper.ui.kit.plain(s.levelName).ifBlank { s.levelId }, s.lastPlayed)
            }, mc)
        }.onFailure { Vesper.log.debug("menu: world summaries unavailable: {}", it.toString()) }
    }
    val serverCount = remember { readServerCount(mc) }
    // Singleplayer when there is a world to continue, otherwise Multiplayer (quick join to the network)
    var mode by remember { mutableStateOf(if (worlds.last != null) Mode.WORLDS else Mode.NETWORK) }

    // measured edges (root px) the hero and the toasts are placed against
    var cardTop by remember { mutableStateOf(0f) }
    var cardBottom by remember { mutableStateOf(0f) }
    var cardLeft by remember { mutableStateOf(0f) }
    var leftRight by remember { mutableStateOf(0f) }
    val density = LocalDensity.current

    BoxWithConstraints(
        Modifier
            .fillMaxSize()
            .pointerInput(Unit) {
                awaitPointerEventScope {
                    while (true) {
                        val e = awaitPointerEvent(PointerEventPass.Initial)
                        val pos = e.changes.firstOrNull()?.position ?: continue
                        pointerPx = pos
                        pointer = Offset(
                            (pos.x / size.width.coerceAtLeast(1) * 2 - 1).coerceIn(-1f, 1f),
                            (pos.y / size.height.coerceAtLeast(1) * 2 - 1).coerceIn(-1f, 1f),
                        )
                    }
                }
            }
            .onPreviewKeyEvent { e ->
                if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                val dir = when (e.key) {
                    Key.DirectionDown -> FocusDirection.Down
                    Key.DirectionUp -> FocusDirection.Up
                    Key.DirectionLeft -> FocusDirection.Left
                    Key.DirectionRight -> FocusDirection.Right
                    else -> return@onPreviewKeyEvent false
                }
                if (rootFocused) runCatching { primary.requestFocus() } else focusManager.moveFocus(dir)
                true
            }
            .focusRequester(rootFocus)
            .onFocusChanged { rootFocused = it.isFocused }
            .focusable()
    ) {
        val compact = maxWidth < 1100.dp || maxHeight < 640.dp
        val edge = if (compact) S.lg else S.xl
        val band = if (compact) 52.dp else 64.dp
        val cardW = if (compact) 272.dp else 340.dp
        val musicOn = VesperConfig.musicWidget

        if (!Perf.noBackdrop) Backdrop(veil = 1f - p(0), px = px, py = py)

        // Hero: the player stands in the open centre between the music card and the play card, feet on the play
        // card's bottom line (the shared ground of the bottom band). Placed from measured edges.
        if (VesperConfig.playerModel && cardBottom > 0f && cardLeft > 0f) {
            with(density) {
                val bottom = cardBottom.toDp()
                // a figure in the scene, not a poster: a bit over half the screen at most
                val left = if (leftRight > 0f) leftRight.toDp() else edge
                val right = cardLeft.toDp()
                // never wider than the free span between the two cards (it shrinks to fit, or steps out). 0.5.2 forced the
                // full size into the span with coerceIn: when the music card was showing in a small window (or for a
                // frame while the cards were first measured) the range was empty, the throw discarded the menu scene,
                // and three in a row closed the menu for the session ("The UI hit a rendering error")
                val span = right - left - S.md * 2
                val h = minOf(bottom - band - (if (compact) 8.dp else 24.dp), maxHeight * 0.56f, span / 0.62f)
                val top = bottom - h
                if (h > 160.dp) {
                    val w = h * 0.62f
                    val cx = (left + right) / 2
                    // the cursor is read inside the hero's frame loop: a mouse move never recomposes the menu
                    PlayerHero(mc, { pointerPx }, p(2), reduced,
                        Modifier.offset(x = cx - w / 2, y = top).size(w, h))
                }
            }
        }

        TopBand(actions, mc, compact, band, edge, p(1), reduced)

        // Bottom band: the music card on the left, the play card on the right, tops aligned. Nothing in between:
        // the open middle belongs to the player.
        Row(
            Modifier.align(Alignment.BottomStart).fillMaxWidth()
                .padding(start = edge, end = edge, bottom = edge + if (compact) 14.dp else 18.dp),
            verticalAlignment = Alignment.Top,
        ) {
            if (musicOn) {
                MusicWidget(mc, compact, cardW, p(4), reduced,
                    Modifier.onGloballyPositioned { leftRight = it.boundsInRoot().right })
            } else leftRight = 0f
            Spacer(Modifier.weight(1f))
            PlayCard(actions, mode, { mode = it }, worlds, serverCount, compact, cardW, p(3), reduced, primary,
                Modifier.onGloballyPositioned { val b = it.boundsInRoot(); cardTop = b.top; cardBottom = b.bottom; cardLeft = b.left })
        }

        Footer(Modifier.align(Alignment.BottomStart).padding(start = edge, bottom = if (compact) 8.dp else 12.dp), p(5))

        // Toasts live bottom-right, stacked on top of the play card they relate to (STYLE-NOTES §9).
        if (cardTop > 0f) {
            // cardTop is from the last layout: right after the window shrinks it can lie below the new bottom edge, and a
            // negative padding throws (0.5.2 discarded the whole menu scene on every window shrink)
            val lift = (with(density) { (constraints.maxHeight - cardTop).toDp() } + S.md).coerceAtLeast(0.dp)
            ToastHost(
                cardW,
                // toasts belong to the shell: they arrive with the top band, never ahead of the entrance
                Modifier.align(Alignment.BottomEnd).padding(bottom = lift, end = edge).graphicsLayer { alpha = p(1) },
            )
        }
    }
}

internal fun players(n: Int) = if (n == 1) "1 player" else "$n players"

// ---------------------------------------------------------------------------------------------------------------
// Backdrop: blurred live panorama (PolyCompose's beneath-blur stratum) cooled to navy, vignette, top band shade.

/** a over b (straight alpha), for pre-compositing layers that always stack the same way. */
internal fun over(a: Color, b: Color): Color {
    val oa = a.alpha + b.alpha * (1f - a.alpha)
    if (oa <= 0f) return Color.Transparent
    fun ch(x: Float, y: Float) = (x * a.alpha + y * b.alpha * (1f - a.alpha)) / oa
    return Color(ch(a.red, b.red), ch(a.green, b.green), ch(a.blue, b.blue), oa)
}

/** World tint: tint @24% over bgDeep @26%, one colour (STYLE-NOTES §3: cooled to navy, #0A0F24 at 35-45%). */
internal val coolLayer: Color = over(C.tint.copy(alpha = 0.24f), C.bgDeep.copy(alpha = 0.26f))
/** The same with the corner vignette (black @45%) on top: the vignette's outer stop. */
internal val coolEdge: Color = over(Color.Black.copy(alpha = 0.45f), coolLayer)

/**
 * Backdrop over the live panorama. Profiled on lavapipe at 1080p, every full-screen layer costs ~2 ms, so it is
 * three draws (v2 had six): tint + vignette as one radial gradient, and the top shade / floor as two partial
 * rects that skip the transparent middle. The v2 sky haze is gone; the hero's backlight carries the accent now.
 */
@Composable
private fun Backdrop(veil: Float, px: Float, py: Float) {
    Canvas(Modifier.fillMaxSize()) {
        val w = size.width; val h = size.height
        // tint + vignette, heaviest at the corners; the centre drifts a little against the pointer (depth)
        val c = Offset(w * 0.55f - px * 16.dp.toPx(), h * 0.42f - py * 8.dp.toPx())
        drawRect(Brush.radialGradient(0f to coolLayer, 0.6f to coolLayer, 1f to coolEdge, center = c, radius = maxOf(w, h) * 0.78f))
        // top band shade: the nav reads over bright sky
        val topH = h * 0.24f
        drawRect(Brush.verticalGradient(0f to C.bgDeep.copy(alpha = 0.78f), 0.5f to C.bgDeep.copy(alpha = 0.25f), 1f to Color.Transparent, startY = 0f, endY = topH),
            size = androidx.compose.ui.geometry.Size(w, topH))
        // floor under the cards and the play card
        val floorY = h * 0.55f
        drawRect(Brush.verticalGradient(0f to Color.Transparent, 1f to C.bgDeep.copy(alpha = 0.72f), startY = floorY, endY = h),
            topLeft = Offset(0f, floorY), size = androidx.compose.ui.geometry.Size(w, h - floorY))
        if (veil > 0.001f) drawRect(C.bgDeep.copy(alpha = veil))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Top band: wordmark | text nav with an accent underline | icon buttons + account pill

@Composable
private fun TopBand(actions: MenuActions, mc: Minecraft, compact: Boolean, band: Dp, edge: Dp, p: Float, reduced: Boolean) {
    Box(
        Modifier.fillMaxWidth().height(band).padding(horizontal = edge)
            .graphicsLayer { alpha = p; translationY = if (reduced) 0f else (1f - p) * -8.dp.toPx() },
    ) {
        Row(Modifier.align(Alignment.CenterStart), verticalAlignment = Alignment.CenterVertically) {
            // the mark sits clearly apart from the word (gap > letter spacing), and the word reads as one name
            StarMark(C.text, if (compact) 17.dp else 20.dp)
            Spacer(Modifier.width(if (compact) 10.dp else 13.dp))
            BasicText("VESPER", style = textStyle(if (compact) 15.sp else 18.sp, C.text, FontWeight.SemiBold, 0.16f, family = T.display))
        }
        Row(Modifier.align(Alignment.Center), horizontalArrangement = Arrangement.spacedBy(if (compact) 2.dp else 6.dp)) {
            NavItem("Play", true, compact) {}
            NavItem("Worlds", false, compact) { actions.singleplayer() }
            NavItem("Servers", false, compact) { actions.multiplayer() }
            if (actions.hasMods) NavItem("Mods", false, compact) { actions.mods() }
            NavItem("Settings", false, compact) { actions.settings() }
        }
        Row(Modifier.align(Alignment.CenterEnd), verticalAlignment = Alignment.CenterVertically) {
            if (actions.hasOther) {
                IconButton(Icons.undo, "Other menu", compact) { actions.other() }
                Spacer(Modifier.width(S.xs))
            }
            IconButton(Icons.appWindow, "Classic menu", compact) { actions.classic() }
            Spacer(Modifier.width(S.xs))
            IconButton(Icons.power, "Quit game", compact) { actions.quit() }
            Spacer(Modifier.width(if (compact) S.sm else S.md))
            AccountPill(mc, compact)
        }
    }
}

@Composable
private fun NavItem(label: String, active: Boolean, compact: Boolean, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val lit by animateFloatAsState(if (hovered || focused || active) 1f else 0f, M.hover())
    val under by animateFloatAsState(if (active) 1f else if (hovered || focused) 0.45f else 0f, M.hover())
    Box(
        Modifier
            .onGloballyPositioned { Harness.cardBounds("nav-$label", it.boundsInRoot(), 1f) }
            .clip(RoundedCornerShape(R.sm))
            .then(if (focused) Modifier.border(2.dp, C.focus, RoundedCornerShape(R.sm)) else Modifier)
            .clickable(interactionSource = source, indication = null, onClick = onClick)
            .padding(horizontal = if (compact) 8.dp else 12.dp, vertical = if (compact) 8.dp else 10.dp),
    ) {
        // the label sits on the band's centre line; the underline hangs below it without moving it
        BasicText(label, style = textStyle(if (compact) 12.sp else 14.sp, lerpColor(C.textMuted, C.text, lit), FontWeight.Medium, family = T.display))
        // the accent underline: rounded, left-aligned to the label, grows from its start
        Box(
            Modifier.align(Alignment.BottomStart).offset(y = if (compact) 7.dp else 8.dp)
                .width(if (compact) 18.dp else 22.dp).height(2.5.dp)
                .graphicsLayer { scaleX = under; alpha = under; transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0f, 0.5f) }
                .background(if (active) C.accent else C.textMuted, RoundedCornerShape(50)),
        )
    }
}

@Composable
internal fun IconButton(icon: LineIcon, label: String, compact: Boolean, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val pressed by source.collectIsPressedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed) M.PRESS_SCALE else 1f, M.press())
    val d = if (compact) 32.dp else 38.dp
    val dens = androidx.compose.ui.platform.LocalDensity.current.density
    Box(contentAlignment = Alignment.TopCenter) {
        Box(
            Modifier.size(d)
                .onGloballyPositioned { Harness.cardBounds("icon-$label", it.boundsInRoot(), dens) }
                .graphicsLayer { scaleX = press; scaleY = press }
                .clip(CircleShape)
                .background(C.surfaceHover.copy(alpha = 0.7f * lit), CircleShape)
                .then(if (focused) Modifier.border(2.dp, C.focus, CircleShape) else Modifier)
                .clickable(interactionSource = source, indication = null, onClick = onClick),
            contentAlignment = Alignment.Center,
        ) { Icon(icon, lerpColor(C.textMuted, C.text, lit), if (compact) 17.dp else 19.dp) }
        // hover label under the icon (icon-only controls still say what they do)
        Box(
            Modifier.floating().offset(y = d + 6.dp).graphicsLayer { alpha = lit; translationY = (1f - lit) * -4.dp.toPx() }
                .background(C.glassStrong, RoundedCornerShape(R.sm)).border(1.dp, C.rim, RoundedCornerShape(R.sm))
                .padding(horizontal = S.sm, vertical = 4.dp),
        ) { BasicText(label, style = textStyle(T.caption, C.text, FontWeight.Medium), maxLines = 1, softWrap = false) }
    }
}

@Composable
private fun AccountPill(mc: Minecraft, compact: Boolean) {
    val user = mc.user
    val shape = RoundedCornerShape(50)
    Row(
        Modifier.height(if (compact) 34.dp else 40.dp)
            .onGloballyPositioned { Harness.cardBounds("account-pill", it.boundsInRoot(), 1f) }
            .background(C.glass, shape).border(1.dp, C.rim, shape)
            // click: the account switcher
            .clip(shape).clickable { (mc.screen as? VesperMenuScreen)?.navigating = true; dev.toprak.vesper.account.AccountsScreen.open(mc.screen) }
            .padding(start = 4.dp, end = if (compact) S.md else S.lg),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        McPlayerFace(user.profileId, Modifier.clip(RoundedCornerShape(R.sm)), size = if (compact) 26.dp else 32.dp)
        Spacer(Modifier.width(S.sm))
        BasicText(user.name.uppercase(), style = textStyle(if (compact) 11.sp else 12.sp, C.text, FontWeight.SemiBold, 0.06f, family = T.display), maxLines = 1)
    }
}

@Composable
internal fun StatusDot(state: PingState?, size: Dp = 7.dp) {
    // "no answer" is not known-broken: amber; green when it answers; grey while checking
    val c = when (state) { is PingState.Online -> C.ok; is PingState.Offline -> C.warn; else -> C.textFaint }
    Box(Modifier.size(size).background(c, CircleShape))
}

// ---------------------------------------------------------------------------------------------------------------
// Play card: segmented Network / Worlds, a summary, ONE electric-blue primary action, a quiet footer row

@Composable
private fun PlayCard(
    actions: MenuActions, mode: Mode, setMode: (Mode) -> Unit, worlds: Worlds, serverCount: Int,
    compact: Boolean, width: Dp, p: Float, reduced: Boolean, primary: FocusRequester, modifier: Modifier = Modifier,
) {
    val shape = RoundedCornerShape(R.lg + 4.dp)
    val net = NetworkStatus.states[NetworkCards.NETWORK]
    val pad = if (compact) S.md else S.lg
    val density = LocalDensity.current
    Column(
        modifier
            .graphicsLayer { alpha = p; translationY = if (reduced) 0f else (1f - p) * 20.dp.toPx() }
            .width(width)
            .onGloballyPositioned { Harness.cardBounds("play-card", it.boundsInRoot(), 1f) }
            .then(if (Perf.noShadow) Modifier else Modifier.cheapShadow(shape))
            .background(Brush.verticalGradient(0f to C.accent.copy(alpha = 0.16f), 0.45f to C.glassStrong.copy(alpha = 0.86f), 1f to C.glassStrong), shape)
            .border(1.dp, Brush.verticalGradient(0f to C.accent.copy(alpha = 0.32f), 0.5f to C.rim, 1f to C.rim), shape)
            .padding(pad),
    ) {
        Segmented(listOf("Singleplayer", "Multiplayer"), mode.ordinal, { setMode(Mode.entries[it]) }, compact, reduced)
        Spacer(Modifier.height(if (compact) S.md else S.lg))

        val showNet by animateFloatAsState(if (mode == Mode.NETWORK) 1f else 0f, if (reduced) tween(150) else M.page())
        Box {
            // both summaries share the slot; the outgoing one fades/slides out as the new one comes in
            if (showNet > 0.01f) Box(Modifier.graphicsLayer { alpha = showNet; translationX = (1f - showNet) * 12.dp.toPx() }) {
                Summary(
                    tile = { Icon(Icons.globe, C.text, if (compact) 26.dp else 32.dp, stroke = 1.6f) },
                    title = "Toprak Network",
                    line = when (net) {
                        is PingState.Online -> "${players(net.online)} online" + (net.latencyMs?.let { " · $it ms" } ?: "")
                        is PingState.Offline -> if (net.reason == "Unknown host") "Address didn’t resolve" else "No answer · retrying"
                        else -> "Checking status…"
                    },
                    state = net ?: PingState.Checking, compact = compact,
                    trailing = if (net is PingState.Offline) ({ RetryButton(compact) }) else null,
                )
            }
            if (showNet < 0.99f) Box(Modifier.graphicsLayer { alpha = 1f - showNet; translationX = showNet * -12.dp.toPx() }) {
                Summary(
                    tile = { McItemIcon(Items.GRASS_BLOCK, Modifier, if (compact) 28.dp else 34.dp, 1f) },
                    title = worlds.title ?: worlds.last?.let { ChatFormatting.stripFormatting(it) ?: it } ?: "Singleplayer",
                    line = when {
                        worlds.last != null && worlds.playedAt > 0L -> "Last played · ${dev.toprak.vesper.ui.kit.relativeTime(worlds.playedAt).replaceFirstChar { it.lowercase() }}"
                        worlds.last != null -> "Last played"
                        else -> "No worlds yet"
                    },
                    state = null, compact = compact,
                )
            }
        }
        Spacer(Modifier.height(if (compact) S.md else S.lg))
        val (label, onPrimary) = when {
            // Join stays the primary action even when the status ping gets no answer: the ping can fail where a
            // join works (NAT hairpin, a proxy that hides status); the re-check sits next to the status line
            mode == Mode.NETWORK -> "Join Toprak Network" to { actions.join(NetworkCards.all.first()) }
            worlds.last != null -> "Continue" to { actions.continueWorld(worlds.last) }
            else -> "Create a world" to { actions.createWorld() }
        }
        PrimaryButton(label, onPrimary, compact, Modifier.focusRequester(primary)
            .onGloballyPositioned { Harness.cardBounds("primary", it.boundsInRoot(), density.density) }, icon = Icons.playSolid)
        Spacer(Modifier.height(if (compact) S.md else S.lg))
        Box(Modifier.fillMaxWidth().height(1.dp).background(C.rim))
        Spacer(Modifier.height(if (compact) S.sm else S.md))
        Row(verticalAlignment = Alignment.CenterVertically) {
            val meta = if (mode == Mode.NETWORK) (when (serverCount) { 0 -> "No saved servers"; 1 -> "1 saved server"; else -> "$serverCount saved servers" })
                else if (worlds.count == 1) "1 world" else "${worlds.count} worlds"
            BasicText(meta, Modifier.weight(1f), style = textStyle(T.caption, C.textMuted, tabular = true))
            if (mode == Mode.NETWORK) GhostButton("Server list", compact) { actions.multiplayer() }
            else GhostButton("All worlds", compact) { actions.singleplayer() }
        }
    }
}

@Composable
private fun Summary(tile: @Composable () -> Unit, title: String, line: String, state: PingState?, compact: Boolean,
                    trailing: (@Composable () -> Unit)? = null) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        val t = if (compact) 48.dp else 60.dp
        Box(
            Modifier.size(t).background(Color.White.copy(alpha = 0.06f), RoundedCornerShape(R.md + 2.dp))
                .border(1.dp, C.rim, RoundedCornerShape(R.md + 2.dp)),
            contentAlignment = Alignment.Center,
        ) { tile() }
        Spacer(Modifier.width(if (compact) S.md else 14.dp))
        Column(Modifier.weight(1f)) {
            BasicText(title, style = textStyle(if (compact) T.bodyLg else T.title, C.text, FontWeight.SemiBold, family = T.display), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(2.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (state != null) { StatusDot(state, 7.dp); Spacer(Modifier.width(6.dp)) }
                BasicText(line, style = textStyle(T.bodySm, C.textMuted, tabular = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (trailing != null) { Spacer(Modifier.width(S.sm)); trailing() }
    }
}

/** Small "check again" for the network status (icon button with a hover label, spins once per press). */
@Composable
private fun RetryButton(compact: Boolean) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    var turns by remember { mutableStateOf(0) }
    val spin by animateFloatAsState(turns * 360f, M.page())
    val d = if (compact) 30.dp else 34.dp
    Box(
        Modifier.size(d).clip(CircleShape)
            .background(Color.White.copy(alpha = 0.04f + 0.08f * lit), CircleShape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else C.rim, CircleShape)
            .clickable(interactionSource = source, indication = null) { turns++; NetworkStatus.retryNow() },
        contentAlignment = Alignment.Center,
    ) { Icon(Icons.refresh, lerpColor(C.textMuted, C.text, lit), if (compact) 14.dp else 16.dp, Modifier.graphicsLayer { rotationZ = spin }) }
}

@Composable
private fun Segmented(labels: List<String>, selected: Int, onSelect: (Int) -> Unit, compact: Boolean, reduced: Boolean) {
    val shape = RoundedCornerShape(R.md)
    val pos by animateFloatAsState(selected.toFloat(), if (reduced) tween(120) else M.page())
    BoxWithConstraints(
        Modifier.fillMaxWidth().height(if (compact) 30.dp else 34.dp)
            .background(C.bgDeep.copy(alpha = 0.45f), shape).border(1.dp, C.rim, shape).padding(3.dp),
    ) {
        val segW = maxWidth / labels.size
        // the active pill travels between segments on a critically damped spring (STYLE-NOTES §10)
        Box(
            Modifier.width(segW).fillMaxHeight()
                .graphicsLayer { translationX = pos * segW.toPx() }
                // neutral raised pill: the electric blue is kept for the one primary action below
                .background(Color.White.copy(alpha = 0.13f), RoundedCornerShape(R.md - 3.dp))
                .border(1.dp, Color.White.copy(alpha = 0.10f), RoundedCornerShape(R.md - 3.dp)),
        )
        Row(Modifier.matchParentSize()) {
            labels.forEachIndexed { i, label ->
                val source = remember { MutableInteractionSource() }
                val hovered by source.collectIsHoveredAsState()
                val focused by source.collectIsFocusedAsState()
                val on = 1f - kotlin.math.abs(pos - i).coerceIn(0f, 1f)
                val density = LocalDensity.current
                Box(
                    Modifier.weight(1f).fillMaxHeight().clip(RoundedCornerShape(R.md - 3.dp))
                        .onGloballyPositioned { Harness.cardBounds("seg-$i", it.boundsInRoot(), density.density) }
                        .then(if (focused) Modifier.border(2.dp, C.focus, RoundedCornerShape(R.md - 3.dp)) else Modifier)
                        .clickable(interactionSource = source, indication = null) { onSelect(i) },
                    contentAlignment = Alignment.Center,
                ) {
                    BasicText(label, style = textStyle(if (compact) 12.sp else 13.sp,
                        lerpColor(if (hovered) C.text else C.textMuted, C.text, on), if (on > 0.5f) FontWeight.SemiBold else FontWeight.Medium, family = T.display))
                }
            }
        }
    }
}

@Composable
internal fun PrimaryButton(label: String, onClick: () -> Unit, compact: Boolean, modifier: Modifier = Modifier, icon: LineIcon = Icons.playSolid) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val pressed by source.collectIsPressedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed) M.PRESS_SCALE else 1f, M.press())
    val shape = RoundedCornerShape(R.md + 2.dp)
    Box(
        modifier
            .graphicsLayer { scaleX = press; scaleY = press }
            .fillMaxWidth().height(if (compact) 42.dp else 52.dp)
            // the blue glow grows with hover (tokens: shadow.button -> button-hover)
            .then(if (Perf.noShadow) Modifier else Modifier.dropShadow(shape, Shadow(radius = (6 + 4 * lit).dp, color = C.accentGlow.copy(alpha = C.accentGlow.alpha * (0.35f + 0.35f * lit)), offset = DpOffset(0.dp, 2.dp))))
            .background(Brush.verticalGradient(0f to lerpColor(C.accentHover, Color.White, 0.12f * lit), 1f to lerpColor(C.accent, C.accentHover, lit)), shape)
            .focusHalo(shape, focused)
            .border(if (focused) 2.dp else 1.dp, if (focused) Color.White else Color.White.copy(alpha = 0.16f), shape)
            .clip(shape)
            .clickable(interactionSource = source, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        // the play triangle sits 2 units right inside its 24-unit icon box (6 left, 4 right): measured at 1080p the
        // icon + label group was 3 px right of the button's centre (Continue, Resume), so it is pulled back optically
        Row(Modifier.offset(x = if (icon === Icons.playSolid) -opticalPlayShift(compact) else 0.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(icon, C.onAccent, if (compact) 15.dp else 18.dp, filled = icon === Icons.playSolid)
            Spacer(Modifier.width(S.sm))
            BasicText(label, style = textStyle(if (compact) T.body else T.bodyLg, C.onAccent, FontWeight.SemiBold, family = T.display), maxLines = 1)
        }
    }
}

/** Half the play glyph's uneven side padding at the icon size used (2 of 24 units, both sides): ~1.5-2 dp. */
internal fun opticalPlayShift(compact: Boolean): Dp = if (compact) 1.5.dp else 2.dp

@Composable
private fun GhostButton(label: String, compact: Boolean, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val pressed by source.collectIsPressedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed) M.PRESS_SCALE else 1f, M.press())
    val shape = RoundedCornerShape(R.sm)
    Row(
        Modifier
            .graphicsLayer { scaleX = press; scaleY = press }
            .height(if (compact) 28.dp else 32.dp)
            .clip(shape)
            .background(Color.White.copy(alpha = 0.03f + 0.07f * lit), shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(C.rimStrong, Color.White.copy(alpha = 0.35f), lit), shape)
            .clickable(interactionSource = source, indication = null, onClick = onClick)
            .padding(horizontal = if (compact) 10.dp else 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BasicText(label, style = textStyle(if (compact) 11.sp else T.caption, C.text, FontWeight.Medium, family = T.display))
        Spacer(Modifier.width(6.dp))
        Icon(Icons.arrowRight, C.text, 13.dp, Modifier.graphicsLayer { translationX = lit * 2.dp.toPx() })
    }
}

@Composable
internal fun Footer(modifier: Modifier, p: Float) {
    Row(modifier.graphicsLayer { alpha = p }, verticalAlignment = Alignment.CenterVertically) {
        StarMark(C.textMuted, 9.dp)
        Spacer(Modifier.width(6.dp))
        BasicText("Vesper ${Vesper.version()}  ·  Minecraft 1.21.11 (Fabric)", style = textStyle(11.5.sp, C.textMuted, FontWeight.Medium, 0.02f))
    }
}

/**
 * Keyboard/controller focus on a filled blue button: a ring 3 dp OUTSIDE the button. A blue focus border on a blue
 * button (0.5.2) was invisible, so arrow-key players couldn't tell that Continue or Resume was selected.
 */
internal fun Modifier.focusHalo(shape: Shape, focused: Boolean): Modifier = if (!focused) this else this.drawBehind {
    val g = 3.dp.toPx(); val w = 2.dp.toPx()
    val outline = shape.createOutline(androidx.compose.ui.geometry.Size(size.width + 2 * g, size.height + 2 * g), layoutDirection, this)
    translate(-g, -g) { drawOutline(outline, C.focus, style = androidx.compose.ui.graphics.drawscope.Stroke(w)) }
}

/** Measures its content freely but takes no space, centred on the parent's top (hover labels). */
internal fun Modifier.floating(): Modifier = this.layout { measurable, _ ->
    val p = measurable.measure(androidx.compose.ui.unit.Constraints())
    layout(0, 0) { p.place(-p.width / 2, 0) }
}

/**
 * Edge definition without a halo (0.5.1). The 0.5.0 surfaces had either a feathered drop shadow (pause panel 56 dp,
 * play card 48 dp, toasts 28 dp: a soft, bottom-heavy band that read as a ghost layer around the glass on a bright
 * blurred world) or two offset fills grown 3 dp past the edge (a second translucent slab peeking out under every
 * card). Now: one fill with exactly the surface's shape, pushed 1 dp down at low opacity, so the only thing outside
 * the glass is a hairline contact line under its bottom edge. The rim carries the edge; nothing reads as a layer.
 */
internal fun Modifier.cheapShadow(shape: Shape, lit: Float = 0f): Modifier = this.drawBehind {
    val outline = shape.createOutline(size, layoutDirection, this)
    translate(0f, 1.dp.toPx()) { drawOutline(outline, Color.Black.copy(alpha = 0.22f + 0.04f * lit)) }
}

/** Glass surface: translucent navy fill, 1 px rim (brighter when lit), wide soft shadow, focus ring. */
internal fun Modifier.glass(shape: Shape, lit: Float, focused: Boolean, shadow: Boolean = true): Modifier =
    this
        .then(if (shadow && !Perf.noShadow) Modifier.cheapShadow(shape, lit) else Modifier)
        .clip(shape)
        // a touch more opaque than v2: the world behind is sharp now
        .background(lerpColor(C.glass.copy(alpha = 0.7f), C.glassHover, lit), shape)
        .then(
            if (focused) Modifier.border(2.dp, C.focus, shape)
            // light catches the top edge: brighter rim at the top fading to the normal rim
            else Modifier.border(1.dp, Brush.verticalGradient(0f to lerpColor(C.rimStrong, Color.White.copy(alpha = 0.32f), lit), 0.35f to lerpColor(C.rim, C.rimStrong, lit), 1f to lerpColor(C.rim, C.rimStrong, lit)), shape)
        )