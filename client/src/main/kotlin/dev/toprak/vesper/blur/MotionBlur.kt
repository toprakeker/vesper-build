package dev.toprak.vesper.blur

import com.mojang.blaze3d.buffers.GpuBuffer
import com.mojang.blaze3d.buffers.Std140Builder
import com.mojang.blaze3d.pipeline.RenderPipeline
import com.mojang.blaze3d.shaders.UniformType
import com.mojang.blaze3d.systems.RenderSystem
import com.mojang.blaze3d.textures.FilterMode
import com.mojang.blaze3d.textures.GpuTexture
import com.mojang.blaze3d.textures.GpuTextureView
import com.mojang.blaze3d.textures.TextureFormat
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import net.fabricmc.fabric.api.client.rendering.v1.hud.HudElementRegistry
import net.fabricmc.loader.api.FabricLoader
import net.minecraft.client.Minecraft
import net.minecraft.client.renderer.MappableRingBuffer
import net.minecraft.client.renderer.RenderPipelines
import net.minecraft.resources.Identifier
import java.util.OptionalInt
import kotlin.math.abs
import kotlin.math.pow
import kotlin.math.sqrt

/**
 * In-game motion blur (0.5.1), our own implementation on Minecraft's public blaze3d API (no mixin, no post-chain
 * JSON, nothing from PolyBlur): one full-screen pass with our pipeline + shader (`shaders/post/motion_blur.fsh`),
 * so it runs on whatever GpuDevice the game uses (OpenGL, or Polydium's Vulkan device).
 *
 * When: once per frame, after the world and the held item are drawn and before the HUD/GUI (a Fabric HUD element
 * registered first runs at that point), so the HUD, chat and screens stay sharp. Not drawn with F1 (the game skips
 * the HUD pass) or while a screen is open unless "Blur behind menus" is on.
 *
 * - Frame blend: out = mix(current, previous output, k), k = base^(dt * 60): the same trail length in seconds at
 *   60 and at 240 fps.
 * - Camera motion: a line blur along the screen-space motion of the camera's rotation, measured in degrees per
 *   second and turned into a fixed exposure (strength x 1/30 s), so it is also frame-rate independent.
 * - "Only while turning": the effect fades in with the camera's angular speed (none when looking still).
 * - Keep the hand sharp: pixels that did not change since the previous frame (the held item, anything fixed on
 *   screen) are left alone.
 * - PolyBlur (Polyfrost's motion blur mod) installed and on: Vesper's blur stays off (never two blurs).
 *
 * Cost: one pass + two texture copies at screen size, two extra RGBA8 textures; nothing when off.
 */
object MotionBlur {
    private val PIPELINE: RenderPipeline = RenderPipeline.builder(RenderPipelines.POST_PROCESSING_SNIPPET)
        .withLocation(Identifier.fromNamespaceAndPath("vesper", "pipeline/motion_blur"))
        .withVertexShader(Identifier.withDefaultNamespace("core/screenquad"))
        .withFragmentShader(Identifier.fromNamespaceAndPath("vesper", "post/motion_blur"))
        .withSampler("CurrentSampler")
        .withSampler("HistorySampler")
        .withSampler("PreviousSampler")
        .withUniform("MotionBlurConfig", UniformType.UNIFORM_BUFFER)
        .build()

    private const val UBO_SIZE = 32

    private var hist: GpuTexture? = null; private var histView: GpuTextureView? = null
    private var temp: GpuTexture? = null; private var tempView: GpuTextureView? = null
    private var prev: GpuTexture? = null; private var prevView: GpuTextureView? = null
    private var ubo: MappableRingBuffer? = null
    private var w = 0; private var h = 0
    /** History holds a valid previous frame (cleared on resize, toggles, screens, dimension changes...). */
    private var primed = false
    private var lastNanos = 0L
    private var lastYaw = Float.NaN; private var lastPitch = Float.NaN
    private var angSpeed = 0f   // deg/s, smoothed
    private var lastLevel: Any? = null
    private var failed = false
    @Volatile var lastFrameMs = 0.0; private set
    /** Why it is not drawing right now (for the settings page and the test harness). */
    @Volatile var status: String = "off"; private set

    fun init() {
        HudElementRegistry.addFirst(Identifier.fromNamespaceAndPath("vesper", "motion_blur")) { _, _ -> runCatching { frame() }.onFailure { fail(it) } }
    }

    private fun fail(t: Throwable) {
        if (!failed) Vesper.log.error("Motion blur failed; switched off for this session", t)
        failed = true; status = "failed: ${t.javaClass.simpleName}"; release()
    }

    // ---- PolyBlur: defer when it is installed and switched on
    private var pbCheckedAt = 0L
    private var pbOn = false
    fun polyBlurActive(): Boolean {
        if (!FabricLoader.getInstance().isModLoaded("polyblur")) return false
        val now = System.currentTimeMillis()
        if (now - pbCheckedAt > 2000) {
            pbCheckedAt = now
            pbOn = runCatching {
                val trees = org.polyfrost.oneconfig.api.config.v1.ConfigManager.active().trees()
                val t = trees.firstOrNull { it.id?.contains("polyblur", true) == true }
                    ?: return@runCatching true // installed but its config isn't readable: assume it's on
                // PolyBlur 2.2 calls its master switch "isEnabled"
                val p = t.getProp("isEnabled") ?: t.getProp("enabled") ?: t.getProp("motionBlur") ?: t.getProp("enable")
                (p?.get() as? Boolean) ?: true
            }.getOrDefault(true)
        }
        return pbOn
    }

    private fun frame() {
        val mc = Minecraft.getInstance()
        val now = System.nanoTime()
        val dt = if (lastNanos == 0L) 1f / 60f else ((now - lastNanos) / 1e9f).coerceIn(1e-4f, 0.1f)
        lastNanos = now
        trackCamera(mc, dt)
        val why = when {
            failed -> status
            !VesperConfig.motionBlur -> "off"
            polyBlurActive() -> "PolyBlur is on: Vesper's blur steps aside"
            mc.level == null || mc.player == null -> "no world"
            mc.screen != null && !VesperConfig.motionBlurInMenus -> "menu open"
            VesperConfig.motionBlurStrength <= 0f -> "strength 0"
            else -> null
        }
        if (why != null) { status = why; primed = false; if (why == "off" || why.startsWith("PolyBlur")) release(); return }
        if (mc.level !== lastLevel) { lastLevel = mc.level; primed = false }
        val target = mc.mainRenderTarget
        val color = target.colorTexture ?: return
        val colorView = target.colorTextureView ?: return
        ensure(target.width, target.height, color.format)
        val enc = RenderSystem.getDevice().createCommandEncoder()
        if (!primed) {
            enc.copyTextureToTexture(color, hist!!, 0, 0, 0, 0, 0, w, h)
            enc.copyTextureToTexture(color, prev!!, 0, 0, 0, 0, 0, w, h)
            primed = true; status = "on"; return
        }
        val t0 = System.nanoTime()
        val strength = (VesperConfig.motionBlurStrength / 100f).coerceIn(0f, 1f)
        // "Only while turning": fade in between 20 and 120 deg/s of camera rotation
        val gate = if (VesperConfig.motionBlurWhen == 1) ((angSpeed - 20f) / 100f).coerceIn(0f, 1f) else 1f
        val mode = VesperConfig.motionBlurMode
        // frame blend: share of the previous output per 1/60 s, mapped per actual frame time
        val share60 = 0.88f * strength * gate
        val share = if (share60 <= 0f) 0f else share60.pow(dt * 60f)
        // camera motion: rotation this frame as a UV vector, scaled to an exposure of strength x 1/30 s
        val fovY = mc.options.fov().get().toFloat().coerceIn(30f, 110f)
        val aspect = w.toFloat() / h.coerceAtLeast(1)
        val fovX = Math.toDegrees(2.0 * kotlin.math.atan(kotlin.math.tan(Math.toRadians(fovY / 2.0)) * aspect)).toFloat()
        val exposure = strength * gate * (1f / 30f)
        var dx = yawRate / fovX * exposure; var dy = pitchRate / fovY * exposure
        val len = sqrt(dx * dx + dy * dy)
        if (len > 0.12f) { dx *= 0.12f / len; dy *= 0.12f / len }
        val samples = (8 + (len * w / 6f)).toInt().coerceIn(8, 32)
        val ring = ubo!!
        enc.mapBuffer(ring.currentBuffer(), false, true).use { view ->
            Std140Builder.intoBuffer(view.data())
                .putVec4(share, if (mode == 1) 1f else 0f, if (VesperConfig.motionBlurSharpHand) 1f else 0f, samples.toFloat())
                .putVec4(dx, -dy, 0.012f, 0f)
        }
        val sampler = RenderSystem.getSamplerCache().getClampToEdge(FilterMode.LINEAR)
        enc.createRenderPass({ "Vesper motion blur" }, tempView!!, OptionalInt.empty()).use { pass ->
            pass.setPipeline(PIPELINE)
            RenderSystem.bindDefaultUniforms(pass)
            pass.bindTexture("CurrentSampler", colorView, sampler)
            pass.bindTexture("HistorySampler", histView!!, sampler)
            pass.bindTexture("PreviousSampler", prevView!!, sampler)
            pass.setUniform("MotionBlurConfig", ring.currentBuffer())
            pass.draw(0, 3)
        }
        ring.rotate()
        // raw frame -> previous (for the static mask), blurred result -> screen and history
        enc.copyTextureToTexture(color, prev!!, 0, 0, 0, 0, 0, w, h)
        enc.copyTextureToTexture(temp!!, color, 0, 0, 0, 0, 0, w, h)
        val t = hist; hist = temp; temp = t
        val tv = histView; histView = tempView; tempView = tv
        lastFrameMs = (System.nanoTime() - t0) / 1e6
        status = "on"
    }

    private var yawRate = 0f; private var pitchRate = 0f
    private fun trackCamera(mc: Minecraft, dt: Float) {
        val cam = mc.gameRenderer.mainCamera
        val yaw = cam.yRot(); val pitch = cam.xRot()
        if (lastYaw.isNaN()) { lastYaw = yaw; lastPitch = pitch }
        var dyaw = yaw - lastYaw
        while (dyaw > 180f) dyaw -= 360f
        while (dyaw < -180f) dyaw += 360f
        val dp = pitch - lastPitch
        lastYaw = yaw; lastPitch = pitch
        // a teleport or respawn snaps the camera: don't smear that
        if (abs(dyaw) > 90f || abs(dp) > 60f) { primed = false; yawRate = 0f; pitchRate = 0f; return }
        val k = (dt * 25f).coerceIn(0f, 1f)
        yawRate += (dyaw / dt - yawRate) * k
        pitchRate += (dp / dt - pitchRate) * k
        angSpeed = sqrt(yawRate * yawRate + pitchRate * pitchRate)
    }

    private fun ensure(nw: Int, nh: Int, fmt: TextureFormat) {
        if (hist != null && nw == w && nh == h) return
        release()
        val dev = RenderSystem.getDevice()
        val usage = GpuTexture.USAGE_COPY_DST or GpuTexture.USAGE_COPY_SRC or GpuTexture.USAGE_TEXTURE_BINDING or GpuTexture.USAGE_RENDER_ATTACHMENT
        fun make(n: String) = dev.createTexture({ "vesper motion blur $n" }, usage, fmt, nw, nh, 1, 1)
        hist = make("history").also { histView = dev.createTextureView(it) }
        temp = make("output").also { tempView = dev.createTextureView(it) }
        prev = make("previous").also { prevView = dev.createTextureView(it) }
        if (ubo == null) ubo = MappableRingBuffer({ "vesper motion blur config" }, GpuBuffer.USAGE_UNIFORM or GpuBuffer.USAGE_MAP_WRITE, UBO_SIZE)
        w = nw; h = nh; primed = false
    }

    private fun release() {
        listOf(histView, tempView, prevView).forEach { runCatching { it?.close() } }
        listOf(hist, temp, prev).forEach { runCatching { it?.close() } }
        hist = null; temp = null; prev = null; histView = null; tempView = null; prevView = null
        w = 0; h = 0; primed = false
    }
}
