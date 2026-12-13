package dev.toprak.vesper.ui

import kotlin.math.abs
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * Mouse-look geometry for the menu player: known cursor positions projected against the hero box as the menu lays
 * it out (1920x1080 at GUI scale 3 and 854x480), solved to the pose the renderer gets.
 */
class HeroLookTest {
    // hero boxes (window px) measured from the v5 harness runs: 1080p and 480p
    private val boxes = listOf(
        floatArrayOf(800f, 360f, 320f, 604f),
        floatArrayOf(356f, 160f, 142f, 268f),
        floatArrayOf(1100f, 200f, 500f, 800f), // off-centre box: the eye must follow the box, not the screen
    )

    /** Pose after the spring has settled on the cursor. */
    private fun settled(cx: Float, cy: Float, b: FloatArray, spin: Float = 0f): HeroLook.Pose {
        val t = HeroLook.target(cx, cy, b[0], b[1], b[2], b[3])
        return HeroLook.pose(t[0], t[1], spin)
    }

    @Test fun eyeSitsOnTheBoxAxisInTheUpperBody() {
        for (b in boxes) {
            val e = HeroLook.eye(b[0], b[1], b[2], b[3])
            assertEquals(b[0] + b[2] / 2f, e[0], 0.01f)
            val frac = (e[1] - b[1]) / b[3]
            assertTrue(frac in 0.08f..0.25f, "eye at $frac of the box height")
        }
    }

    @Test fun cursorStraightAboveTheHeadFacesTheViewerAndLooksUp() {
        for (b in boxes) {
            val e = HeroLook.eye(b[0], b[1], b[2], b[3])
            for (dy in listOf(20f, 120f, 400f)) {
                val p = settled(e[0], e[1] - dy, b)
                assertEquals(0f, p.headWorldYaw, 0.01f, "world yaw with the cursor ${dy}px above the head")
                // relative to the body it must cancel the body's three-quarter rest turn exactly
                assertEquals(-p.bodyYaw, p.headYaw, 0.01f)
                assertTrue(p.headPitch < -1f, "looks up (pitch ${p.headPitch})")
            }
            val below = settled(e[0], e[1] + 200f, b)
            assertEquals(0f, below.headWorldYaw, 0.01f)
            assertTrue(below.headPitch > 1f)
        }
    }

    @Test fun leftAndRightAreMirrorImages() {
        for (b in boxes) {
            val e = HeroLook.eye(b[0], b[1], b[2], b[3])
            for (dx in listOf(15f, 80f, 300f, 900f)) {
                val l = settled(e[0] - dx, e[1], b); val r = settled(e[0] + dx, e[1], b)
                assertEquals(l.headWorldYaw, -r.headWorldYaw, 0.01f, "symmetric at ±$dx px")
                assertTrue(l.headWorldYaw > 0f && r.headWorldYaw < 0f)
                assertEquals(l.headPitch, r.headPitch, 0.01f)
                // the body follows a little, the same amount either way around its rest turn
                assertEquals(l.bodyYaw - HeroLook.REST_YAW, -(r.bodyYaw - HeroLook.REST_YAW), 0.01f)
            }
        }
    }

    @Test fun nineCursorPositions() {
        val b = boxes[0]
        val e = HeroLook.eye(b[0], b[1], b[2], b[3])
        val grid = listOf(-500f, 0f, 500f)
        for (gy in listOf(-300f, 0f, 300f)) for (gx in grid) {
            val p = settled(e[0] + gx, e[1] + gy, b)
            when {
                gx == 0f -> assertEquals(0f, p.headWorldYaw, 0.01f)
                gx < 0f -> assertTrue(p.headWorldYaw > 20f)
                else -> assertTrue(p.headWorldYaw < -20f)
            }
            when {
                gy == 0f -> assertEquals(0f, p.headPitch, 0.01f)
                gy < 0f -> assertTrue(p.headPitch < -15f)
                else -> assertTrue(p.headPitch > 15f)
            }
        }
    }

    @Test fun neckLimitWhileSpunByHand() {
        val b = boxes[0]
        val e = HeroLook.eye(b[0], b[1], b[2], b[3])
        val p = settled(e[0], e[1] - 50f, b, spin = 170f)
        assertTrue(abs(p.headYaw) <= HeroLook.NECK_LIMIT + 0.01f)
    }
}
