package dev.toprak.vesper.ui

import dev.toprak.vesper.VesperConfig
import net.minecraft.client.Minecraft
import net.minecraft.client.renderer.CubeMap
import net.minecraft.resources.Identifier
import kotlin.math.PI

/**
 * The vanilla title panorama, drawn with our own camera: a slow constant yaw drift plus a small parallax offset
 * that follows the mouse through a critically damped spring (no overshoot, heavy and calm). Uses the panorama
 * texture vanilla already registered; only a second vertex buffer is created. Render thread only.
 */
object VesperPanorama {
    private const val DRIFT_DEG_PER_S = 1.1f
    private const val PARALLAX_YAW = 6f
    private const val PARALLAX_PITCH = 2.5f
    private const val BASE_PITCH = 8f

    private var cube: CubeMap? = null
    private var spin = 0f
    private var last = 0L
    private var x = 0f; private var vx = 0f
    private var y = 0f; private var vy = 0f

    fun render(mc: Minecraft) {
        val c = cube ?: CubeMap(Identifier.withDefaultNamespace("textures/gui/title/background/panorama")).also { cube = it }
        val now = System.nanoTime()
        val dt = if (last == 0L) 0f else ((now - last) / 1e9f).coerceIn(0f, 0.05f)
        last = now

        val still = VesperConfig.reducedMotion
        if (!still) spin = (spin + dt * DRIFT_DEG_PER_S) % 360f

        var tx = 0f; var ty = 0f
        if (!still && VesperConfig.parallax) {
            val w = mc.window.screenWidth.coerceAtLeast(1)
            val h = mc.window.screenHeight.coerceAtLeast(1)
            tx = ((mc.mouseHandler.xpos() / w) * 2 - 1).toFloat().coerceIn(-1f, 1f)
            ty = ((mc.mouseHandler.ypos() / h) * 2 - 1).toFloat().coerceIn(-1f, 1f)
        }
        // critically damped spring, response ~0.9 s (omega = 2π / response)
        val omega = (2 * PI / VesperTokens.Motion.PARALLAX_RESPONSE_S).toFloat()
        val k = omega * omega; val d = 2 * omega
        vx += (k * (tx - x) - d * vx) * dt; x += vx * dt
        vy += (k * (ty - y) - d * vy) * dt; y += vy * dt

        c.render(mc, BASE_PITCH + y * PARALLAX_PITCH, -(spin + x * PARALLAX_YAW))
    }
}
