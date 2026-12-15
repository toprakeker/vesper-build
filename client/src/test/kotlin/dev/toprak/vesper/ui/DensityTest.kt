package dev.toprak.vesper.ui

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** Vesper screens follow the player's GUI scale around the tuned GUI-3 size (0.5.3 public-release QA). */
class DensityTest {
    private fun d(h: Int, gs: Int, max: Int) = VesperDensity.forWindow(h, gs, max)

    @Test fun guiThreeAt1080pKeepsTheTunedSize() = assertEquals(1.5f, d(1080, 3, 4), 0.001f)

    @Test fun largestScaleOfASmallWindowKeepsTheOldSize() {
        // 854x480 allows GUI 2 at most: that is the reference there, so nothing changes for 480p players on Auto
        assertEquals(0.9f, d(480, 2, 2), 0.001f)
    }

    @Test fun biggerGuiScaleMakesVesperBigger() {
        assertTrue(d(1080, 4, 4) > d(1080, 3, 4))
        assertTrue(d(1080, 3, 4) > d(1080, 2, 4))
        assertTrue(d(1080, 2, 4) > d(1080, 1, 4))
    }

    @Test fun theNudgeIsGentleAndBounded() {
        assertEquals(1.5f * 1.1547f, d(1080, 4, 4), 0.01f)   // sqrt(4/3)
        assertEquals(1.5f * 0.75f, d(1080, 1, 4), 0.001f)    // clamped at 0.75x
        assertTrue(d(4320, 8, 8) <= 2.5f)
        assertTrue(d(200, 1, 1) >= 0.9f)
    }
}
