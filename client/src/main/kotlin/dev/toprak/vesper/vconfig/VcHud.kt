@file:OptIn(org.polyfrost.oneconfig.api.ui.v1.ExperimentalOneConfigUiApi::class)

package dev.toprak.vesper.vconfig

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.foundation.hoverable
import dev.toprak.vesper.ui.kit.pointInput
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.VesperOptions
import dev.toprak.vesper.ui.lerpColor
import dev.toprak.vesper.ui.textStyle
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.GuiGraphics
import org.polyfrost.compose.minecraft.screen.ComposeScreen
import org.polyfrost.oneconfig.api.hud.v1.Hud
import org.polyfrost.oneconfig.api.hud.v1.HudManager
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T
import kotlin.math.abs
import kotlin.math.roundToInt

/** HUD elements registered with OneConfig (every OneConfig HUD mod's instances). */
object Huds {
    fun all(): List<Hud> = runCatching { HudManager.instances() }.getOrElse { emptyList() }
    fun owner(h: Hud): String {
        val pkg = h.javaClass.name
        return Mods.modIdFor(h.id ?: "")?.let { id -> net.fabricmc.loader.api.FabricLoader.getInstance().getModContainer(id).map { it.metadata.name }.orElse(id) }
            ?: pkg.split('.').getOrNull(2)?.replaceFirstChar { it.uppercase() } ?: "HUD"
    }
    fun save(h: Hud) { h.tree?.let(Oc::markDirty) }
}

/** HUD page inside VesperConfig: the list (visibility, settings) and the way into the layout editor. */
@Composable
internal fun HudPage(st: VcState) {
    @Suppress("UNUSED_VARIABLE") val rev = st.revision
    val mc = Minecraft.getInstance()
    val huds = remember(st.revision) { Huds.all() }
    Row(verticalAlignment = Alignment.CenterVertically) {
        VcButton("Edit layout", VcIcons.move, primary = true, enabled = mc.level != null) {
            mc.schedule { VcHudScreen.openFrom(mc.screen) }
        }
        Spacer(Modifier.width(S.md))
        VcButton("OneConfig HUD editor", VcIcons.external, enabled = mc.level != null) { mc.schedule { OcHooks.openClassicHudEditor() } }
        Spacer(Modifier.width(S.lg))
        if (mc.level == null) BasicText("Join a world to move HUD elements. Their settings work from here.", style = textStyle(T.caption, C.textMuted))
    }
    if (huds.isEmpty()) { Empty("No OneConfig HUD elements are loaded."); return }
    huds.groupBy { Huds.owner(it) }.toSortedMap().forEach { (owner, list) ->
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            BasicText(owner.uppercase(), Modifier.padding(start = 4.dp), style = textStyle(T.caption, C.textSecondary, FontWeight.SemiBold, tracking = 0.08f, family = T.display))
            val shape = RoundedCornerShape(R.lg)
            Column(Modifier.fillMaxWidth().clip(shape).background(C.surface.copy(alpha = 0.72f), shape).border(1.dp, C.stroke, shape)) {
                list.forEachIndexed { i, h ->
                    if (i > 0) Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp).heightIn(min = 1.dp, max = 1.dp).background(C.stroke.copy(alpha = 0.7f)))
                    HudRow(st, h)
                }
            }
        }
    }
}

@Composable
private fun HudRow(st: VcState, h: Hud) {
    @Suppress("UNUSED_VARIABLE") val rev = st.revision // h.hidden is not observable: re-read after every write
    var open by remember(h) { mutableStateOf(false) }
    val (src, lit, focused) = rememberHover()
    Column {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 52.dp).background(C.surfaceHover.copy(alpha = 0.4f * lit))
                .then(if (focused) Modifier.border(2.dp, C.focus) else Modifier)
                .clickable(interactionSource = src, indication = null) { open = !open }
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(VcIcons.chevronDown, C.textMuted, 15.dp, Modifier.let { if (open) it else it })
            Spacer(Modifier.width(S.sm))
            Column(Modifier.weight(1f)) {
                BasicText(h.title ?: h.id ?: "HUD", style = textStyle(T.body, C.text, FontWeight.SemiBold))
                BasicText("${(h.customScale * 100).roundToInt()}%  ·  ${if (h.locked) "locked" else "movable"}", style = textStyle(T.caption, C.textMuted, tabular = true))
            }
            BasicText(if (h.hidden) "Hidden" else "Shown", style = textStyle(T.caption, C.textMuted))
            Spacer(Modifier.width(S.sm))
            VcSwitch(!h.hidden) { on -> h.hidden = !on; Huds.save(h); st.revision++ }
        }
        if (open) {
            val t = h.tree
            if (t == null) Empty("This element has no settings.")
            else Column(Modifier.fillMaxWidth().padding(start = 18.dp, end = 8.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Oc.tabs(t).forEach { tab -> tab.sections.forEach { s -> SectionCard("${tab.name} · ${s.name}".removeSuffix(" · General").removePrefix("General · "), s.rows, st, t) } }
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------- editor

/** Where OneConfig really draws a HUD (GUI units) and how to move it, read through its public API. */
internal object HudGeom {
    private val bodyBounds by lazy {
        runCatching { HudManager::class.java.getMethod("bodyBounds\$hud", Hud::class.java, FloatArray::class.java) }.getOrNull()
    }
    private val restoreDefaults by lazy { runCatching { Hud::class.java.getMethod("restoreCapturedDefaults\$hud") }.getOrNull() }

    /** [x, y, w, h] of the element's drawn frame in GUI units: OneConfig's own bounds (what its editor uses). */
    fun frame(h: Hud): FloatArray {
        val out = FloatArray(4)
        val ok = runCatching { bodyBounds?.invoke(HudManager, h, out) as? Boolean }.getOrNull() == true
        if (ok && out[2] > 0f && out[3] > 0f) return out
        return floatArrayOf(runCatching { h.frameX }.getOrDefault(h.x), runCatching { h.frameY }.getOrDefault(h.y), h.scaledWidth, h.scaledHeight)
    }

    /** Window pixels per GUI unit of the HUD layer (OneConfig's own screen size, so it matches at any GUI scale). */
    fun pxPerUnit(): Float {
        val w = Minecraft.getInstance().window
        val gw = HudManager.guiScreenWidth.takeIf { it > 0f } ?: w.guiScaledWidth.toFloat()
        return w.width / gw.coerceAtLeast(1f)
    }

    fun screen(): Pair<Float, Float> {
        val w = Minecraft.getInstance().window
        val sw = HudManager.guiScreenWidth.takeIf { it > 0f } ?: w.guiScaledWidth.toFloat()
        val sh = HudManager.guiScreenHeight.takeIf { it > 0f } ?: w.guiScaledHeight.toFloat()
        return sw to sh
    }

    /** Drawn frame minus logical position (alignment, padding): constant while one gesture runs. */
    fun offset(h: Hud): Offset { val f = frame(h); return Offset(f[0] - h.x, f[1] - h.y) }

    /**
     * Moves [h] so its drawn frame's top-left lands on ([fx], [fy]) (GUI units), kept on screen. [off] is taken once
     * per gesture: OneConfig refreshes the frame geometry when it draws, so several moves in one frame would
     * otherwise each add the same stale difference.
     */
    fun moveFrameTo(h: Hud, fx: Float, fy: Float, off: Offset = offset(h)) {
        val f = frame(h)
        val (sw, sh) = screen()
        val tx = fx.coerceIn(0f, (sw - f[2]).coerceAtLeast(0f)); val ty = fy.coerceIn(0f, (sh - f[3]).coerceAtLeast(0f))
        h.setAbsolutePosition(tx - off.x, ty - off.y)
    }

    /** OneConfig's default position and 100% scale. */
    fun reset(h: Hud) {
        h.customScale = 1f
        runCatching { restoreDefaults?.invoke(h) }
        if (!runCatching { h.isAtDefaultPosition }.getOrDefault(false)) runCatching { val d = h.defaultPosition() ?: return@runCatching; h.setAbsolutePosition(d.first, d.second) }
    }

    /**
     * A hand-moved element leaves the element it was anchored to (VanillaHUD stacks armor on health, air on
     * hunger...): otherwise OneConfig keeps placing it relative to that anchor and the drag does nothing. Its frame
     * stays exactly where it is.
     */
    fun detach(h: Hud) {
        val a = runCatching { h.anchorTargetId }.getOrNull()
        if (a.isNullOrBlank()) return
        val f = frame(h); val off = offset(h)
        runCatching { h.anchorTargetId = "" }
        h.setAbsolutePosition(f[0] - off.x, f[1] - off.y)
    }
}

/**
 * Vesper's HUD layout editor: the live game HUD stays visible underneath (this screen draws no background); each
 * OneConfig HUD element gets a frame exactly where OneConfig draws it (its own bounds), which you drag 1:1 from
 * where you grabbed it, snap to the screen edges and centre lines and to other elements' edges and centres (guide
 * lines), and scale from the corner handle (top-left stays put). Arrow keys move the selection (Shift = 10),
 * +/- scale it, R resets it, H hides it. Positions are written with OneConfig's own `Hud.setAbsolutePosition`
 * (section + relative offsets, so they survive GUI scale and window changes) and saved through ConfigManager.
 */
class VcHudScreen(
    /** Where VesperConfig goes back to after the editor (the pause menu, the Vesper menu): 0.5.3 dropped it. */
    private val vcParent: net.minecraft.client.gui.screens.Screen? = null,
) : ComposeScreen(RenderMode.ON_DEMAND, VesperOptions) {
    /**
     * Where a snapped element's frame must end up (GUI units, null = that axis didn't snap). OneConfig re-lays the
     * element out when it draws (centred sections round half units), so the frame can land a unit off the guide;
     * the editor measures the drawn frame on the next frames and nudges it onto the guide.
     */
    internal class Settle(val h: Hud, val x: Float?, val y: Float?) { var tries = 0 }
    internal var settle: Settle? = null
    var selected by mutableStateOf<Hud?>(null)
    var revision by mutableIntStateOf(0)
    var snap by mutableStateOf(true)

    @Composable
    override fun compose() { HudEditor(this) }

    override fun init() {
        super.init()
        // live HUD under the editor: show every element even while a screen is open ("Show in GUIs" off too).
        // Not isConfigUiOpen: that tells OneConfig its own UI draws the HUD, and the in-game HUD pass stops.
        runCatching { HudManager.overrideShowInScreens = true }
        VcHarness.hudEditorOpened(this)
    }

    override fun removed() {
        super.removed()
        runCatching { HudManager.overrideShowInScreens = false }
        Oc.flush()
    }

    override fun onClose() {
        val mc = Minecraft.getInstance()
        mc.schedule { mc.setScreen(VcScreen(VcSection.HUD, vcParent)) }
    }

    override fun isPauseScreen(): Boolean = false
    override fun blurAlpha(): Float = 0f
    override fun drawsPanorama(): Boolean = false
    // no captured-world backdrop: the live game frame (with its HUD) must show through
    override fun wantsBackdrop(): Boolean = false
    override fun renderBackground(g: GuiGraphics, mouseX: Int, mouseY: Int, delta: Float) {} // the HUD must stay visible
    override fun densityScale(): Float = dev.toprak.vesper.ui.VesperDensity.of(client, 0.85f)
    override val drawsControllerFocusRing: Boolean get() = false

    /** Moves [h]'s frame to (gx, gy) in GUI units (editor, keys and the test harness). */
    fun move(h: Hud, gx: Float, gy: Float, off: Offset = HudGeom.offset(h)) { HudGeom.detach(h); HudGeom.moveFrameTo(h, gx, gy, off); Huds.save(h); revision++ }
    /** Scales [h] keeping its top-left corner ([anchor], GUI units, defaults to where it is now). */
    fun scale(h: Hud, s: Float, anchor: Offset? = null) {
        val f = HudGeom.frame(h)
        val x = h.x; val y = h.y
        h.customScale = s.coerceIn(0.3f, 5f)
        val a = anchor ?: Offset(f[0], f[1])
        h.setAbsolutePosition(x + (a.x - f[0]), y + (a.y - f[1]))
        Huds.save(h); revision++
    }
    fun reset(h: Hud) { HudGeom.reset(h); Huds.save(h); revision++ }
    fun toggleHidden(h: Hud) { h.hidden = !h.hidden; Huds.save(h); revision++ }

    companion object {
        /** The editor from VesperConfig's HUD page: Done comes back to that page, and its Esc to where it was opened from. */
        fun openFrom(current: net.minecraft.client.gui.screens.Screen?) {
            Minecraft.getInstance().setScreen(VcHudScreen((current as? VcScreen)?.parent))
        }
    }
}

internal data class Guide(val vertical: Boolean, val at: Float)

private const val SNAP_PX = 6f

/**
 * Snaps a moving box (GUI units) to screen edges/centre and other boxes' edges/centres within [tol] units;
 * returns the new top-left and the guide lines to draw. X and Y snap independently.
 */
internal fun snapBox(x: Float, y: Float, w: Float, h: Float, others: List<Rect>, sw: Float, sh: Float, tol: Float): Triple<Float, Float, List<Guide>> {
    val xs = mutableListOf(0f, sw / 2f, sw); val ys = mutableListOf(0f, sh / 2f, sh)
    for (o in others) { xs += listOf(o.left, o.center.x, o.right); ys += listOf(o.top, o.center.y, o.bottom) }
    var bx = x; var by = y; val guides = ArrayList<Guide>()
    var best = Float.MAX_VALUE; var gx = Float.NaN
    for (t in xs) for (off in floatArrayOf(0f, w / 2f, w)) {
        val d = abs(x + off - t); if (d <= tol && d < best) { best = d; bx = t - off; gx = t }
    }
    if (!gx.isNaN()) guides += Guide(true, gx)
    best = Float.MAX_VALUE; var gy = Float.NaN
    for (t in ys) for (off in floatArrayOf(0f, h / 2f, h)) {
        val d = abs(y + off - t); if (d <= tol && d < best) { best = d; by = t - off; gy = t }
    }
    if (!gy.isNaN()) guides += Guide(false, gy)
    return Triple(bx, by, guides)
}

@Composable
private fun HudEditor(screen: VcHudScreen) {
    // follow the HUD's own layout each frame (sizes change with content)
    var frame by remember { mutableIntStateOf(0) }
    LaunchedEffect(Unit) {
        while (true) {
            withFrameNanos { frame++ }
            val s = screen.settle ?: continue
            if (++s.tries < 2) continue // let OneConfig lay it out once
            val fr = HudGeom.frame(s.h)
            val dx = s.x?.let { it - fr[0] } ?: 0f; val dy = s.y?.let { it - fr[1] } ?: 0f
            if ((abs(dx) > 0.05f && abs(dx) < 4f) || (abs(dy) > 0.05f && abs(dy) < 4f)) {
                // nudge the stored offset inside the section OneConfig already picked (setAbsolutePosition would pick
                // the section again and land on the same rounded spot)
                if (abs(dx) < 4f) s.h.relativeX = s.h.relativeX + dx
                if (abs(dy) < 4f) s.h.relativeY = s.h.relativeY + dy
                Huds.save(s.h)
            }
            if (s.tries > 6 || (abs(dx) <= 0.05f && abs(dy) <= 0.05f)) screen.settle = null
        }
    }
    @Suppress("UNUSED_VARIABLE") val f = frame + screen.revision
    val gs = HudGeom.pxPerUnit()
    val (sw, sh) = HudGeom.screen()
    val huds = Huds.all()
    var guides by remember { mutableStateOf<List<Guide>>(emptyList()) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    val density = LocalDensity.current
    Box(
        Modifier.fillMaxSize().focusRequester(focus).focusable()
            .onPreviewKeyEvent { e ->
                val h = screen.selected ?: return@onPreviewKeyEvent false
                if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                val step = if (e.isShiftPressed) 10f else 1f
                val fr = HudGeom.frame(h)
                when (e.key) {
                    Key.DirectionLeft -> { screen.move(h, fr[0] - step, fr[1]); true }
                    Key.DirectionRight -> { screen.move(h, fr[0] + step, fr[1]); true }
                    Key.DirectionUp -> { screen.move(h, fr[0], fr[1] - step); true }
                    Key.DirectionDown -> { screen.move(h, fr[0], fr[1] + step); true }
                    Key.Equals, Key.Plus, Key.NumPadAdd -> { screen.scale(h, h.customScale + 0.1f); true }
                    Key.Minus, Key.NumPadSubtract -> { screen.scale(h, h.customScale - 0.1f); true }
                    Key.R -> { screen.reset(h); true }
                    Key.H -> { screen.toggleHidden(h); true }
                    else -> false
                }
            }
            .pointerInput(Unit) { detectTapGestures { screen.selected = null } },
    ) {
        // faint centre lines + snap guides
        Canvas(Modifier.fillMaxSize()) {
            val dash = PathEffect.dashPathEffect(floatArrayOf(6f, 6f))
            drawLine(Color.White.copy(alpha = 0.10f), Offset(size.width / 2, 0f), Offset(size.width / 2, size.height), 1f, pathEffect = dash)
            drawLine(Color.White.copy(alpha = 0.10f), Offset(0f, size.height / 2), Offset(size.width, size.height / 2), 1f, pathEffect = dash)
            for (g in guides) {
                if (g.vertical) drawLine(C.focus, Offset(g.at * gs, 0f), Offset(g.at * gs, size.height), 1.5f)
                else drawLine(C.focus, Offset(0f, g.at * gs), Offset(size.width, g.at * gs), 1.5f)
            }
        }
        // z-order: big frames (title, subtitle, tab list, boss bar areas are mostly empty) at the back, small ones in
        // front, the selected element on top, so a click on a visible element never grabs an empty frame over it
        val order = huds.sortedWith(compareBy<Hud> { it === screen.selected }.thenByDescending { HudGeom.frame(it).let { f -> f[2] * f[3] } })
        for (h in order) key(System.identityHashCode(h)) {
            val fr = HudGeom.frame(h)
            val x = fr[0]; val y = fr[1]; val w = fr[2].coerceAtLeast(8f); val hh = fr[3].coerceAtLeast(8f)
            if (VcHarness.enabled) VcHarness.bounds("hud:${h.id ?: h.title}", Rect(x * gs, y * gs, (x + w) * gs, (y + hh) * gs))
            val sel = screen.selected === h
            val (src, lit, _) = rememberHover()
            val wDp = with(density) { (w * gs).toDp() }; val hDp = with(density) { (hh * gs).toDp() }
            // the drag reads the live geometry, never the values of the composition that started it
            val live by androidx.compose.runtime.rememberUpdatedState(Triple(gs, huds, sw to sh))
            val boxRoot = remember(h) { mutableStateOf(Offset.Zero) }
            val downRoot = remember(h) { mutableStateOf(Offset.Zero) }
            val startFrame = remember(h) { mutableStateOf(Offset.Zero) }
            val dragOff = remember(h) { mutableStateOf(Offset.Zero) }
            val lastSnap = remember(h) { mutableStateOf(Offset.Zero) }
            val dragOn = remember(h) { mutableStateOf(false) }
            Box(
                Modifier.offset { IntOffset((x * gs).roundToInt(), (y * gs).roundToInt()) }.size(wDp, hDp)
                    .graphicsLayer { alpha = if (h.hidden) 0.45f else 1f }
                    .hoverable(src)
                    .onGloballyPositioned { boxRoot.value = it.positionInRoot() }
                    // press selects, then the frame follows the pointer 1:1 from where it was grabbed. Positions are
                    // taken in root space (box origin + local point) from the press, not summed from drag deltas:
                    // a drag detector swallows its touch slop, so the old editor lagged the pointer by a few pixels
                    // and a target 3 px from a guide could end outside the snap range
                    .pointInput(
                        onPress = { px, py, _, _ ->
                            screen.selected = h
                            downRoot.value = boxRoot.value + Offset(px, py)
                            dragOn.value = false
                        },
                        onMove = { px, py, _, _ ->
                            if (h.locked) return@pointInput
                            val (g, all, scr) = live
                            val root = boxRoot.value + Offset(px, py)
                            if (!dragOn.value) {
                                // a real drag starts after 2 px (a click must not nudge the element)
                                if ((root - downRoot.value).getDistance() < 2f) return@pointInput
                                dragOn.value = true
                                HudGeom.detach(h)
                                val s0 = HudGeom.frame(h); startFrame.value = Offset(s0[0], s0[1]); dragOff.value = HudGeom.offset(h)
                                runCatching { h.onEditorDragStart() }
                            }
                            val dlt = (root - downRoot.value) / g
                            var nx = startFrame.value.x + dlt.x; var ny = startFrame.value.y + dlt.y
                            if (screen.snap) {
                                val cur = HudGeom.frame(h)
                                val others = all.filter { it !== h && !it.hidden }.map { o -> HudGeom.frame(o).let { Rect(it[0], it[1], it[0] + it[2], it[1] + it[3]) } }
                                val (sx, sy, gd) = snapBox(nx, ny, cur[2], cur[3], others, scr.first, scr.second, SNAP_PX / g)
                                nx = sx; ny = sy; guides = gd; lastSnap.value = Offset(sx, sy)
                            }
                            screen.move(h, nx, ny, dragOff.value)
                        },
                        onRelease = {
                            if (dragOn.value) {
                                // a snapped drag: make sure the drawn frame really sits on the guide
                                if (guides.isNotEmpty()) screen.settle = VcHudScreen.Settle(h,
                                    if (guides.any { it.vertical }) lastSnap.value.x else null, if (guides.any { !it.vertical }) lastSnap.value.y else null)
                                runCatching { h.onEditorDragEnd() }; Huds.save(h); VcHarness.hudMoved(h)
                            }
                            guides = emptyList(); dragOn.value = false
                        },
                    ),
            ) {
                Canvas(Modifier.fillMaxSize()) {
                    val c = if (sel) C.accent else lerpColor(Color.White.copy(alpha = 0.7f), Color.White, lit)
                    drawRect(if (sel) C.accent.copy(alpha = 0.16f) else Color(0xFF0B0E13).copy(alpha = 0.18f + 0.10f * lit))
                    // dark halo under the line keeps it readable over sky and grass alike
                    drawRect(Color.Black.copy(alpha = 0.45f), style = Stroke(3.5f))
                    drawRect(c, style = Stroke(if (sel) 2.5f else 1.5f, pathEffect = if (sel) null else PathEffect.dashPathEffect(floatArrayOf(6f, 4f))))
                }
            }
            // the scale handle is a sibling on the frame's corner (a child outside its parent's bounds gets no input)
            if (sel && !h.locked) {
                val hs = with(density) { 14.dp.toPx() }
                ScaleHandle(screen, h, Modifier.offset { IntOffset(((x + w) * gs - hs / 2).roundToInt(), ((y + hh) * gs - hs / 2).roundToInt()) })
            }
            if (sel || lit > 0.5f || (w * gs > with(density) { 90.dp.toPx() } && hh * gs > with(density) { 30.dp.toPx() })) {
                // active frame: name + scale above it (below when there is no room); others: a quiet name inside
                val active = sel || lit > 0.5f
                val above = y * gs > with(density) { 26.dp.toPx() }
                Box(Modifier.offset {
                        val px = (x * gs).roundToInt()
                        when {
                            !active -> IntOffset(px + 4.dp.roundToPx(), (y * gs).roundToInt() + 4.dp.roundToPx())
                            above -> IntOffset(px, (y * gs - 24.dp.toPx()).roundToInt())
                            else -> IntOffset(px, ((y + hh) * gs + 4.dp.toPx()).roundToInt())
                        }
                    }
                    .clip(RoundedCornerShape(R.xs)).background(if (sel) C.accent else C.glassStrong.copy(alpha = if (active) 0.95f else 0.7f))
                    .padding(horizontal = 6.dp, vertical = 3.dp)) {
                    BasicText(if (active) "${h.title ?: "HUD"}  ${(h.customScale * 100).roundToInt()}%" else (h.title ?: "HUD"),
                        style = textStyle(if (active) T.caption else 11.sp, if (active) Color.White else C.textMuted, FontWeight.Medium, tabular = true), maxLines = 1)
                }
            }
        }
        Toolbar(screen, Modifier.align(Alignment.TopCenter).padding(top = 14.dp))
    }
}

@Composable
private fun ScaleHandle(screen: VcHudScreen, h: Hud, modifier: Modifier) {
    val root = remember(h) { mutableStateOf(Offset.Zero) }
    val down = remember(h) { mutableStateOf(Offset.Zero) }
    val corner = remember(h) { mutableStateOf(Offset.Zero) }
    val startScale = remember(h) { mutableStateOf(1f) }
    val startSize = remember(h) { mutableStateOf(Offset(1f, 1f)) }
    Box(
        modifier.size(14.dp).clip(RoundedCornerShape(3.dp)).background(Color.White).border(2.dp, C.accent, RoundedCornerShape(3.dp))
            .then(if (VcHarness.enabled) Modifier.onGloballyPositioned { VcHarness.bounds("hud-handle", it.boundsInRoot()) } else Modifier)
            .onGloballyPositioned { root.value = it.positionInRoot() }
            .pointInput(
                onPress = { px, py, _, _ ->
                    val f0 = HudGeom.frame(h); corner.value = Offset(f0[0], f0[1]); startScale.value = h.customScale
                    startSize.value = Offset(f0[2].coerceAtLeast(4f), f0[3].coerceAtLeast(4f)); down.value = root.value + Offset(px, py)
                },
                onMove = { px, py, _, _ ->
                    // root-space distance from the press (the handle itself moves while the element grows)
                    val dlt = (root.value + Offset(px, py) - down.value) / HudGeom.pxPerUnit()
                    // proportional: follow whichever axis the pointer moved more, relative to the frame
                    val k = maxOf((startSize.value.x + dlt.x) / startSize.value.x, (startSize.value.y + dlt.y) / startSize.value.y)
                    screen.scale(h, startScale.value * k, corner.value)
                },
                onRelease = { Huds.save(h); VcHarness.hudMoved(h) },
            ),
    )
}

@Composable
private fun Toolbar(screen: VcHudScreen, modifier: Modifier) {
    val shape = RoundedCornerShape(50)
    val h = screen.selected
    @Suppress("UNUSED_VARIABLE") val rev = screen.revision
    Row(
        modifier.clip(shape).background(C.glassStrong, shape).border(1.dp, C.rimStrong, shape).padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Spacer(Modifier.width(4.dp))
        Icon(VcIcons.move, C.text, 15.dp)
        BasicText("HUD editor", style = textStyle(T.bodySm, C.text, FontWeight.SemiBold, family = T.display))
        Box(Modifier.width(1.dp).heightIn(min = 18.dp, max = 18.dp).background(C.stroke))
        BasicText("Snap", style = textStyle(T.caption, C.textMuted))
        VcSwitch(screen.snap) { screen.snap = it }
        if (h != null) {
            Box(Modifier.width(1.dp).heightIn(min = 18.dp, max = 18.dp).background(C.stroke))
            BasicText(h.title ?: "HUD", style = textStyle(T.caption, C.text, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            VcButton("Center") { val f = HudGeom.frame(h); screen.move(h, (HudGeom.screen().first - f[2]) / 2f, f[1]) }
            VcButton("100%") { screen.scale(h, 1f) }
            VcButton("Reset") { screen.reset(h) }
            VcButton(if (h.hidden) "Show" else "Hide", if (h.hidden) VcIcons.eye else VcIcons.eyeOff) { screen.toggleHidden(h) }
        }
        VcButton("Done", primary = true) { screen.onClose() }
    }
}
