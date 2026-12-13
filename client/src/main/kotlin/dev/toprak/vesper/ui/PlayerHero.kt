package dev.toprak.vesper.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.dp
import com.mojang.blaze3d.pipeline.RenderTarget
import com.mojang.blaze3d.platform.Lighting
import com.mojang.blaze3d.vertex.PoseStack
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.dev.Harness
import kotlinx.coroutines.launch
import net.minecraft.client.Minecraft
import net.minecraft.client.renderer.entity.state.AvatarRenderState
import net.minecraft.client.renderer.state.CameraRenderState
import net.minecraft.client.resources.DefaultPlayerSkin
import net.minecraft.world.entity.EntityType
import net.minecraft.world.entity.player.PlayerSkin
import net.minecraft.world.phys.Vec3
import org.joml.Quaternionf
import org.polyfrost.compose.minecraft.preview.McContent
import java.util.function.Supplier
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.sin
import dev.toprak.vesper.ui.VesperTokens.Color_ as C

/** Live pose values the off-screen renderer reads each time it draws (written by the frame loop). */
private class HeroPose {
    var bodyYaw = REST_YAW
    var headYaw = 0f
    var headPitch = 0f
}

/** Where the hero box is on screen (root px), refreshed on every layout pass: resizes and GUI scale changes included. */
private class HeroBox { var rect = Rect.Zero }

/**
 * One axis of the look spring: critically damped, stepped with the exact closed-form solution so it is stable and
 * identical at any frame rate (a 25 fps software renderer and a 240 Hz monitor settle the same way).
 */
private class LookAxis(private val omega: Float) {
    var x = 0f; var v = 0f
    fun step(target: Float, dt: Float) {
        val d = x - target
        val e = exp(-omega * dt)
        val k = v + omega * d
        x = target + (d + k * dt) * e
        v = (v - omega * k * dt) * e
    }
    fun settled(target: Float) = abs(x - target) < 0.02f && abs(v) < 0.2f
}

private const val REST_YAW = HeroLook.REST_YAW
private const val CAMERA_PITCH = HeroLook.CAMERA_PITCH
private const val FEET = HeroLook.FEET

/**
 * Look response: 40 rad/s critically damped = 90% of a cursor jump in ~95 ms, no overshoot (vanilla's inventory
 * model follows instantly and twitches; a heavy spring felt like lag, this sits in between).
 */
private const val LOOK_OMEGA = 40f

/**
 * The signed-in player standing in the open centre: the game's own player renderer (skin, second layer, cape)
 * drawn into a PolyCompose [McContent] off-screen target, so it composites between our Compose layers.
 * No entity or world is needed: an [AvatarRenderState] is filled by hand.
 *
 * - Idle: the vanilla arm sway (driven by ageInTicks) and a slow cape breath.
 * - Mouse-look like vanilla's InventoryScreen model: head yaw/pitch from atan(cursor offset / reach), measured
 *   from the model's eyes, the body follows a part of the yaw; both through a ~95 ms critically damped spring.
 *   The cursor is read in the frame loop (no recomposition per mouse move); the model is redrawn every frame
 *   while it moves and at ~30 Hz while it only breathes.
 * - Drag sideways to spin it (1:1), release and it carries the flick's velocity, then settles back to rest.
 */
@Composable
internal fun PlayerHero(mc: Minecraft, pointer: () -> Offset?, p: Float, reduced: Boolean, modifier: Modifier = Modifier) {
    val skin: Supplier<PlayerSkin>? = remember {
        runCatching { mc.skinManager.createLookup(mc.gameProfile, false) }
            .onFailure { Vesper.log.warn("Couldn't look up the player skin", it) }.getOrNull()
    }
    val pose = remember { HeroPose() }
    val box = remember { HeroBox() }
    val spin = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    var hovered by remember { mutableStateOf(false) }
    val glow by animateFloatAsState(if (hovered) 1f else 0f, spring(dampingRatio = 1f, stiffness = 120f))
    var dragging by remember { mutableStateOf(false) }

    // redraw key for the off-screen target
    var frame by remember { mutableIntStateOf(0) }
    LaunchedEffect(reduced) {
        val yaw = LookAxis(LOOK_OMEGA); val pitch = LookAxis(LOOK_OMEGA)
        var last = 0L
        var lastDraw = 0L
        var lastSpin = Float.NaN
        while (true) {
            withFrameNanos { now ->
                val dt = if (last == 0L) 0f else ((now - last) / 1e9f).coerceIn(0f, 0.05f)
                last = now
                val r = box.rect
                val ptr = pointer()
                var ty = 0f; var tp = 0f
                if (!reduced && ptr != null && r.height > 1f) {
                    // solved in camera space from the model's real eye position (HeroLook): cursor straight above
                    // the head = face pointing at the viewer, whatever the body's rest turn or spin
                    val t = HeroLook.target(ptr.x, ptr.y, r.left, r.top, r.width, r.height)
                    ty = t[0]; tp = t[1]
                }
                if (dt > 0f) { yaw.step(ty, dt); pitch.step(tp, dt) } else { yaw.x = ty; pitch.x = tp }
                val look = HeroLook.pose(yaw.x, pitch.x, spin.value)
                pose.headYaw = look.headYaw
                pose.headPitch = look.headPitch
                pose.bodyYaw = look.bodyYaw
                Harness.heroPose(look.headYaw, look.headPitch, look.bodyYaw, look.headWorldYaw)
                val h = ptr != null && r.contains(ptr)
                if (h != hovered) hovered = h
                val moving = !yaw.settled(ty) || !pitch.settled(tp) || spin.value != lastSpin || dragging
                lastSpin = spin.value
                // every frame while anything moves; ~30 Hz for the idle breath; never in reduce-motion when still
                if (moving || (!reduced && now - lastDraw > 33_000_000L)) { frame++; lastDraw = now }
            }
        }
    }

    Box(
        modifier
            .onGloballyPositioned { box.rect = it.boundsInRoot(); Harness.cardBounds("hero", box.rect, 1f) }
            .graphicsLayer { alpha = p; translationY = if (reduced) 0f else (1f - p) * 18.dp.toPx() }
            .pointerInput(Unit) {
                var last = 0L
                var vel = 0f
                detectHorizontalDragGestures(
                    onDragStart = { dragging = true; scope.launch { spin.stop() }; last = System.nanoTime(); vel = 0f },
                    onDragEnd = {
                        dragging = false
                        // keep the flick's speed, then a soft spring brings it home (interruptible by a new drag)
                        scope.launch { spin.animateTo(0f, spring(dampingRatio = 0.9f, stiffness = 18f), initialVelocity = vel) }
                    },
                    onDragCancel = { dragging = false; scope.launch { spin.animateTo(0f, spring(dampingRatio = 1f, stiffness = 40f)) } },
                ) { _, amount ->
                    val now = System.nanoTime()
                    val dt = ((now - last) / 1e9f).coerceIn(1e-3f, 0.1f)
                    last = now
                    val dDeg = amount / density * 0.9f
                    vel = 0.6f * vel + 0.4f * (dDeg / dt)
                    scope.launch { spin.snapTo(spin.value + dDeg) }
                }
            },
    ) {
        // ground: a pool of cool light the player stands in, a tight contact shadow at the feet and a faint
        // halo behind the body; the pool warms up on hover
        Canvas(Modifier.fillMaxSize()) {
            val cx = size.width / 2f
            val fy0 = size.height * FEET
            val r = size.width * 0.7f
            scale(1f, 0.2f, pivot = Offset(cx, fy0)) {
                // the light pool, brightest just around the feet
                drawCircle(Brush.radialGradient(
                    0f to C.accentHover.copy(alpha = 0.5f + 0.15f * glow), 0.5f to C.accent.copy(alpha = 0.18f + 0.08f * glow), 1f to Color.Transparent,
                    center = Offset(cx, fy0), radius = r), radius = r, center = Offset(cx, fy0))
                // tight contact shadow right under the soles
                drawCircle(Brush.radialGradient(0f to Color.Black.copy(alpha = 0.75f), 0.55f to Color.Black.copy(alpha = 0.4f), 1f to Color.Transparent,
                    center = Offset(cx, fy0), radius = r * 0.28f), radius = r * 0.28f, center = Offset(cx, fy0))
            }
            // a thin lit rim around the pool: reads as a floor disc the figure stands on
            val rr = r * 0.5f
            drawOval(C.accentHover.copy(alpha = 0.16f + 0.22f * glow), topLeft = Offset(cx - rr, fy0 - rr * 0.2f),
                size = androidx.compose.ui.geometry.Size(rr * 2, rr * 0.4f), style = androidx.compose.ui.graphics.drawscope.Stroke(width = 1.25.dp.toPx()))
            // backlight: a cool glow behind head and shoulders separates a dark skin from a dark sky
            val by = size.height * 0.3f
            val br = size.height * 0.52f
            drawCircle(Brush.radialGradient(0f to C.accentHover.copy(alpha = 0.34f + 0.08f * glow), 0.45f to C.accent.copy(alpha = 0.17f + 0.04f * glow), 1f to Color.Transparent,
                center = Offset(cx, by), radius = br), radius = br, center = Offset(cx, by))
        }
        McContent(
            modifier = Modifier.fillMaxSize(),
            live = false,
            maxPx = 1024,
            key = frame,
            fadeInMillis = 250,
            fallback = {},
        ) { target, w, h -> renderPlayer(target, w, h, skin, pose, reduced) }
    }
}

private val startNanos = System.nanoTime()

private fun renderPlayer(rt: RenderTarget, w: Int, h: Int, skinLookup: Supplier<PlayerSkin>?, pose: HeroPose, still: Boolean): Boolean {
    val mc = Minecraft.getInstance()
    val t = if (still) 0f else (System.nanoTime() - startNanos) / 1e9f
    val state = AvatarRenderState().apply {
        skin = skinLookup?.get() ?: DefaultPlayerSkin.get(mc.gameProfile)
        entityType = EntityType.PLAYER
        lightCoords = 0xF000F0
        ageInTicks = t * 20f
        bodyRot = 180f + pose.bodyYaw
        yRot = pose.headYaw
        xRot = pose.headPitch
        boundingBoxWidth = 0.6f
        boundingBoxHeight = 1.8f
        eyeHeight = 1.62f
        nameTag = null
        // a slow breath in the cape while standing still
        capeLean = 4f + 2.5f * sin(t * 0.9f)
        capeFlap = 1.2f * sin(t * 1.7f + 0.6f)
        capeLean2 = 0f
    }
    val size = HeroLook.modelSize(w.toFloat(), h.toFloat())
    val ps = PoseStack()
    // feet at FEET of the target height, model scaled to fill the rest (same projection PolyCompose's own
    // entity preview sets up for its off-screen targets)
    ps.translate(w / 2f, h * FEET - size * (0.9f + 0.0625f), 0f)
    ps.scale(size, size, -size)
    ps.translate(0f, 0.9f + 0.0625f, 0f)
    // a few degrees of camera pitch: we look slightly down on the figure, like a lobby camera
    val tilt = Math.toRadians(CAMERA_PITCH.toDouble()).toFloat()
    ps.mulPose(Quaternionf().rotateZ(PI.toFloat()).mul(Quaternionf().rotateX(tilt)))
    mc.gameRenderer.lighting.setupFor(Lighting.Entry.ENTITY_IN_UI)
    val camera = CameraRenderState().apply {
        orientation = Quaternionf().rotateY(PI.toFloat()).mul(Quaternionf().rotateX(tilt))
        pos = Vec3.ZERO
        entityPos = Vec3.ZERO
    }
    val features = mc.gameRenderer.featureRenderDispatcher
    mc.entityRenderDispatcher.submit(state, camera, 0.0, 0.0, 0.0, ps, features.submitNodeStorage)
    features.renderAllFeatures()
    mc.renderBuffers().bufferSource().endBatch()
    return true
}