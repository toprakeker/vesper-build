package dev.toprak.vesper.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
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
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.dev.Harness
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import net.minecraft.client.Minecraft
import net.minecraft.world.item.Items
import org.polyfrost.compose.minecraft.mc.McItemIcon
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

/** What the pause menu says about where the player is. Sampled twice a second on the client thread. */
private data class PlaceInfo(
    val singleplayer: Boolean,
    val title: String,
    val detail: String,
    val lanPort: Int?,
    val pingMs: Int?,
    val players: Int?,
    val fps: Int,
    val clock: String,
)

private val CLOCK: DateTimeFormatter = DateTimeFormatter.ofPattern("HH:mm")

private fun readPlace(mc: Minecraft): PlaceInfo {
    val sp = mc.hasSingleplayerServer()
    val server = mc.singleplayerServer
    val mode = runCatching { mc.gameMode?.playerMode?.shortDisplayName?.string }.getOrNull()
    val day = runCatching { (mc.level?.dayTime ?: 0L) / 24000L + 1 }.getOrDefault(1L)
    val lan = runCatching { if (server != null && server.isPublished) server.port else null }.getOrNull()
    val conn = mc.connection
    val ping = if (sp) null else runCatching { mc.player?.let { conn?.getPlayerInfo(it.uuid)?.latency } }.getOrNull()?.takeIf { it > 0 }
    val players = if (sp && lan == null) null else runCatching { conn?.onlinePlayers?.size }.getOrNull()
    val title = if (sp) runCatching { server?.worldData?.levelName?.let { net.minecraft.ChatFormatting.stripFormatting(it) ?: it } }.getOrNull()?.ifBlank { null } ?: "Singleplayer"
        else mc.currentServer?.name?.let { net.minecraft.ChatFormatting.stripFormatting(it) ?: it }?.ifBlank { null } ?: "Multiplayer"
    val detail = if (sp) listOfNotNull(mode, "Day $day").joinToString(" · ")
        else listOfNotNull(mc.currentServer?.ip?.ifBlank { null }, mode).joinToString(" · ")
    return PlaceInfo(sp, title, detail, lan, ping, players, mc.fps, LocalTime.now().format(CLOCK))
}

/**
 * The Vesper Game Menu: the live world blurred and dimmed behind one glass panel (Resume in electric blue, the
 * game's destinations as quiet tiles, leave last), small info chips top-right, the music card bottom-left.
 * Opens and closes on a critically damped spring; the world blur grows with it.
 */
@Composable
internal fun VesperPause(screen: VesperPauseScreen, actions: PauseActions, mc: Minecraft) {
    val reduced = VesperConfig.reducedMotion
    val slow = Harness.animationScale
    val open = remember { Animatable(0f) }
    // 0 top band + chips, 1 music card + footer: they follow the panel by a beat on the way in
    val groups = remember { Entrance(2) }
    LaunchedEffect(screen.closing) {
        if (!screen.closing) {
            launch { delay((40 * slow).toLong()); groups.items[0].animateTo(1f, if (reduced) tween((160 * slow).toInt()) else M.page()) }
            launch { delay((90 * slow).toLong()); groups.items[1].animateTo(1f, if (reduced) tween((160 * slow).toInt()) else M.page()) }
            open.animateTo(1f, if (reduced) tween((160 * slow).toInt()) else spring(dampingRatio = 1f, stiffness = 380f / (slow * slow)))
        } else {
            // out along the same path, quicker than in: the game is what the player wants back
            open.animateTo(0f, if (reduced) tween((100 * slow).toInt()) else spring(dampingRatio = 1f, stiffness = 900f / (slow * slow)))
            screen.finishClose()
        }
    }
    LaunchedEffect(Unit) { snapshotFlow { open.value }.collect { screen.appear = it } }
    fun g(i: Int) = minOf(groups.items[i].value, open.value)

    var place by remember { mutableStateOf(readPlace(mc)) }
    LaunchedEffect(Unit) { while (true) { delay(500); place = readPlace(mc) } }

    val focusManager = LocalFocusManager.current
    val primary = remember { FocusRequester() }
    val rootFocus = remember { FocusRequester() }
    var rootFocused by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { runCatching { rootFocus.requestFocus() } }

    BoxWithConstraints(
        Modifier.fillMaxSize()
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
        val panelW = if (compact) 340.dp else 384.dp

        // dim: one radial draw, lighter in the middle (the panel's own glass does the rest), heavier at the edges
        Canvas(Modifier.fillMaxSize()) {
            val a = open.value
            if (a > 0.001f) drawRect(
                Brush.radialGradient(
                    0f to C.bgDeep.copy(alpha = 0.30f * a), 0.55f to C.bgDeep.copy(alpha = 0.42f * a), 1f to Color.Black.copy(alpha = 0.62f * a),
                    center = Offset(size.width * 0.5f, size.height * 0.48f), radius = maxOf(size.width, size.height) * 0.72f,
                )
            )
            // top shade: the band reads over bright sky and over the HUD icons some mods draw up there
            val topH = size.height * 0.16f
            if (a > 0.001f) drawRect(Brush.verticalGradient(0f to C.bgDeep.copy(alpha = 0.55f * a), 1f to Color.Transparent, startY = 0f, endY = topH),
                size = androidx.compose.ui.geometry.Size(size.width, topH))
        }

        PauseBand(place, compact, band, edge, g(0), reduced)

        PausePanel(actions, place, compact, panelW, open.value, reduced, primary, Modifier.align(Alignment.Center))

        // music card bottom-left, never reaching under the centred panel
        if (VesperConfig.musicWidget) {
            val w = minOf(if (compact) 272.dp else 340.dp, (maxWidth - panelW) / 2 - edge - S.lg)
            if (w > 220.dp) {
                MusicWidget(mc, compact, w, g(1), reduced,
                    Modifier.align(Alignment.BottomStart).padding(start = edge, bottom = edge + if (compact) 14.dp else 18.dp))
            }
        }
        Footer(Modifier.align(Alignment.BottomStart).padding(start = edge, bottom = if (compact) 8.dp else 12.dp), g(1))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Top band: the wordmark and where you are in the app ("Paused"), live info chips on the right

@Composable
private fun PauseBand(place: PlaceInfo, compact: Boolean, band: Dp, edge: Dp, p: Float, reduced: Boolean) {
    Box(
        Modifier.fillMaxWidth().height(band).padding(horizontal = edge)
            .graphicsLayer { alpha = p; translationY = if (reduced) 0f else (1f - p) * -8.dp.toPx() },
    ) {
        Row(Modifier.align(Alignment.CenterStart), verticalAlignment = Alignment.CenterVertically) {
            StarMark(C.text, if (compact) 17.dp else 20.dp)
            Spacer(Modifier.width(if (compact) 10.dp else 13.dp))
            BasicText("VESPER", style = textStyle(if (compact) 15.sp else 18.sp, C.text, FontWeight.SemiBold, 0.16f, family = T.display))
            Spacer(Modifier.width(if (compact) S.md else S.lg))
            Box(Modifier.width(1.dp).height(if (compact) 14.dp else 18.dp).background(C.rimStrong))
            Spacer(Modifier.width(if (compact) S.md else S.lg))
            BasicText("Paused", style = textStyle(if (compact) 12.sp else 14.sp, C.textMuted, FontWeight.Medium, family = T.display))
        }
        Row(Modifier.align(Alignment.CenterEnd), horizontalArrangement = Arrangement.spacedBy(if (compact) 6.dp else S.sm), verticalAlignment = Alignment.CenterVertically) {
            if (!place.singleplayer) {
                place.pingMs?.let { InfoChip(Icons.signal, "$it ms", compact, dot = pingColor(it)) }
                place.players?.let { InfoChip(Icons.users, "$it online", compact) }
            } else if (place.lanPort != null) {
                InfoChip(Icons.wifi, "LAN · ${place.lanPort}", compact, dot = C.ok)
            }
            InfoChip(Icons.gauge, "${place.fps} FPS", compact)
            InfoChip(Icons.clock, place.clock, compact)
        }
    }
}

private fun pingColor(ms: Int): Color = when { ms < 80 -> C.ok; ms < 180 -> C.warn; else -> C.danger }

@Composable
private fun InfoChip(icon: LineIcon, text: String, compact: Boolean, dot: Color? = null) {
    val shape = RoundedCornerShape(50)
    Row(
        Modifier.height(if (compact) 28.dp else 32.dp)
            .background(C.glass.copy(alpha = 0.72f), shape).border(1.dp, C.rim, shape)
            .padding(horizontal = if (compact) 10.dp else 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (dot != null) { Box(Modifier.size(6.dp).background(dot, RoundedCornerShape(50))); Spacer(Modifier.width(6.dp)) }
        else { Icon(icon, C.textMuted, if (compact) 12.dp else 14.dp, stroke = 2.2f); Spacer(Modifier.width(6.dp)) }
        BasicText(text, style = textStyle(if (compact) 11.sp else 12.5.sp, C.text, FontWeight.Medium, tabular = true), maxLines = 1)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The panel: where you are, ONE electric-blue Resume, the game's destinations, leave last

private class PauseEntry(val icon: LineIcon, val label: String, val onClick: () -> Unit)

@Composable
private fun PausePanel(
    actions: PauseActions, place: PlaceInfo, compact: Boolean, width: Dp, p: Float, reduced: Boolean,
    primary: FocusRequester, modifier: Modifier,
) {
    val shape = RoundedCornerShape(R.lg + 6.dp)
    val pad = if (compact) S.md else 20.dp
    val density = LocalDensity.current
    Column(
        modifier
            .graphicsLayer {
                alpha = if (dev.toprak.vesper.dev.Probe.hidePanels) 0f else p
                // materialize: a small scale-up from just below centre, in step with the world blur
                val s = if (reduced) 1f else 0.94f + 0.06f * p
                scaleX = s; scaleY = s
                translationY = if (reduced) 0f else (1f - p) * 14.dp.toPx()
                transformOrigin = TransformOrigin(0.5f, 0.6f)
            }
            .width(width)
            .then(if (Perf.noShadow) Modifier else Modifier.cheapShadow(shape))
            .then(Modifier.onGloballyPositioned { Harness.cardBounds("pause-panel", it.boundsInRoot(), density.density) })
            .background(Brush.verticalGradient(0f to C.accent.copy(alpha = 0.14f), 0.35f to C.glassStrong.copy(alpha = 0.84f), 1f to C.glassStrong.copy(alpha = 0.92f)), shape)
            .border(1.dp, Brush.verticalGradient(0f to C.accent.copy(alpha = 0.30f), 0.4f to C.rim, 1f to C.rim), shape)
            .padding(pad),
    ) {
        // where you are
        Row(verticalAlignment = Alignment.CenterVertically) {
            val t = if (compact) 44.dp else 52.dp
            Box(
                Modifier.size(t).background(Color.White.copy(alpha = 0.06f), RoundedCornerShape(R.md + 2.dp))
                    .border(1.dp, C.rim, RoundedCornerShape(R.md + 2.dp)),
                contentAlignment = Alignment.Center,
            ) {
                if (place.singleplayer) McItemIcon(Items.GRASS_BLOCK, Modifier, if (compact) 26.dp else 32.dp, 1f)
                else Icon(Icons.globe, C.text, if (compact) 22.dp else 26.dp, stroke = 1.6f)
            }
            Spacer(Modifier.width(if (compact) S.md else 14.dp))
            Column(Modifier.weight(1f)) {
                BasicText(place.title, style = textStyle(if (compact) T.bodyLg else T.title, C.text, FontWeight.SemiBold, family = T.display),
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(2.dp))
                BasicText(place.detail, style = textStyle(T.bodySm, C.textMuted, tabular = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        Spacer(Modifier.height(if (compact) S.md else 20.dp))
        PrimaryButton("Resume", actions::resume, compact,
            Modifier.focusRequester(primary).onGloballyPositioned { Harness.cardBounds("pause-resume", it.boundsInRoot(), density.density) },
            icon = Icons.playSolid)
        Spacer(Modifier.height(if (compact) S.sm else S.md))

        val entries = buildList {
            add(PauseEntry(Icons.settings, "Options", actions::options))
            add(PauseEntry(Icons.trophy, "Advancements", actions::advancements))
            add(PauseEntry(Icons.chart, "Statistics", actions::statistics))
            if (actions.hasMods) add(PauseEntry(Icons.puzzle, "Mods", actions::mods))
            if (actions.canOpenToLan) add(PauseEntry(Icons.wifi, "Open to LAN", actions::openToLan))
            // VesperConfig (every mod's settings) and the account switcher (part B, 0.5)
            // back to this menu when it closes (0.5.2 dropped the player into the running game)
            // its own glyph: next to Mod Menu's "Mods" both tiles had the same puzzle piece
            add(PauseEntry(dev.toprak.vesper.ui.kit.PI.sliders, "Mod settings", actions::modSettings))
            add(PauseEntry(Icons.users, "Accounts", actions::accounts))
        }
        val gap = if (compact) 6.dp else S.sm
        Column(verticalArrangement = Arrangement.spacedBy(gap)) {
            entries.chunked(2).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(gap)) {
                    // an odd one out takes the whole row instead of leaving a hole
                    row.forEach { e -> PauseTile(e.icon, e.label, compact, Modifier.weight(1f), onClick = e.onClick) }
                }
            }
        }

        Spacer(Modifier.height(if (compact) S.md else S.lg))
        Box(Modifier.fillMaxWidth().height(1.dp).background(C.rim))
        Spacer(Modifier.height(if (compact) S.sm else S.md))
        Row(verticalAlignment = Alignment.CenterVertically) {
            val leave = if (place.singleplayer) "Save and quit to title" else "Disconnect"
            PauseTile(Icons.logOut, leave, compact,
                Modifier.weight(1f).onGloballyPositioned { Harness.cardBounds("pause-quit", it.boundsInRoot(), density.density) },
                quiet = true, onClick = actions::quit)
            Spacer(Modifier.width(gap))
            ClassicTile(compact) { actions.classic() }
        }
    }
}

/** Secondary destination: quiet glass tile, line icon + label, lights up on hover/focus, 0.97 press. */
@Composable
private fun PauseTile(icon: LineIcon, label: String, compact: Boolean, modifier: Modifier, quiet: Boolean = false, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val pressed by source.collectIsPressedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed) M.PRESS_SCALE else 1f, M.press())
    val shape = RoundedCornerShape(R.md)
    Row(
        modifier
            .onGloballyPositioned { Harness.cardBounds("pause-tile-$label", it.boundsInRoot(), 1f) }
            .graphicsLayer { scaleX = press; scaleY = press }
            .height(if (compact) 36.dp else 42.dp)
            .clip(shape)
            .background(Color.White.copy(alpha = (if (quiet) 0.02f else 0.045f) + 0.075f * lit), shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(C.rim, C.rimStrong, lit), shape)
            .clickable(interactionSource = source, indication = null, onClick = onClick)
            .padding(horizontal = if (compact) 12.dp else 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, lerpColor(C.textMuted, C.text, lit), if (compact) 15.dp else 17.dp, stroke = 1.9f)
        Spacer(Modifier.width(if (compact) S.sm else 10.dp))
        BasicText(label, style = textStyle(if (compact) 12.5.sp else 14.sp, C.text, FontWeight.Medium, family = T.display),
            maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** Square tile for the vanilla Game Menu (other mods' buttons live there), with a hover label under it. */
@Composable
private fun ClassicTile(compact: Boolean, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val pressed by source.collectIsPressedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    val press by animateFloatAsState(if (pressed) M.PRESS_SCALE else 1f, M.press())
    val shape = RoundedCornerShape(R.md)
    val d = if (compact) 36.dp else 42.dp
    Box(contentAlignment = Alignment.TopCenter) {
        Box(
            Modifier.size(d)
                .onGloballyPositioned { Harness.cardBounds("pause-classic", it.boundsInRoot(), 1f) }
                .graphicsLayer { scaleX = press; scaleY = press }
                .clip(shape)
                .background(Color.White.copy(alpha = 0.02f + 0.075f * lit), shape)
                .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(C.rim, C.rimStrong, lit), shape)
                .clickable(interactionSource = source, indication = null, onClick = onClick),
            contentAlignment = Alignment.Center,
        ) { Icon(Icons.appWindow, lerpColor(C.textMuted, C.text, lit), if (compact) 15.dp else 17.dp, stroke = 1.9f) }
        Box(
            Modifier.floating().offset(y = d + 8.dp).graphicsLayer { alpha = lit; translationY = (1f - lit) * -4.dp.toPx() }
                .background(C.glassStrong, RoundedCornerShape(R.sm)).border(1.dp, C.rim, RoundedCornerShape(R.sm))
                .padding(horizontal = S.sm, vertical = 4.dp),
        ) { BasicText("Classic Game Menu", style = textStyle(T.caption, C.text, FontWeight.Medium), maxLines = 1, softWrap = false) }
    }
}
