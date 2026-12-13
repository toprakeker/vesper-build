package dev.toprak.vesper.media

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SeekTest {
    private fun track(pos: Long, playing: Boolean = true, at: Long = 0L, canSeek: Boolean = true) = SystemTrack(
        app = "Spotify", title = "Nightcall", artist = "Kavinsky", album = "OutRun", playing = playing,
        positionMs = pos, durationMs = 258_000, sampledAt = at, canPrev = true, canNext = true, canToggle = true,
        artId = null, canSeek = canSeek,
    )

    private val s = 1_000_000_000L // 1 s in ns

    @Test fun pointerToFraction() {
        assertEquals(0f, Seek.fraction(-10f, 200f))
        assertEquals(0.5f, Seek.fraction(100f, 200f))
        assertEquals(1f, Seek.fraction(250f, 200f))
        assertEquals(0f, Seek.fraction(10f, 0f), "unmeasured bar")
        assertEquals(0f, Seek.fraction(Float.NaN, 200f))
    }

    @Test fun fractionToWholeSeconds() {
        assertEquals(129_000L, Seek.target(0.5f, 258_000), "half of 4:18 = 2:09")
        assertEquals(0L, Seek.target(0f, 258_000))
        assertEquals(258_000L, Seek.target(1f, 258_000))
        assertEquals(258_000L, Seek.target(2f, 258_000), "clamped")
        assertEquals(0L, Seek.target(0.5f, 0), "no length, no target")
        assertEquals(61_000L, Seek.target(61_900f / 258_000f, 258_000), "floored to the second shown")
    }

    @Test fun lateOldPositionIsOverruledThenTrusted() {
        val guard = 120_000L to 10 * s
        // 0.5 s after seeking to 2:00 the player still says 0:30: keep showing ~2:00.5
        val (shown, hold) = Seek.reconcile(track(30_000, at = 10 * s + s / 2), guard, 10 * s + s / 2)
        assertTrue(hold)
        assertEquals(120_500L, shown!!.positionMs)
        // the player caught up: trust it, guard ends
        val (caught, hold2) = Seek.reconcile(track(121_000, at = 11 * s), guard, 11 * s)
        assertFalse(hold2)
        assertEquals(121_000L, caught!!.positionMs)
        // too long ago: whatever the player says
        val (late, hold3) = Seek.reconcile(track(30_000, at = 20 * s), guard, 20 * s)
        assertFalse(hold3)
        assertEquals(30_000L, late!!.positionMs)
    }

    @Test fun pausedSeekDoesNotDrift() {
        val (shown, hold) = Seek.reconcile(track(5_000, playing = false, at = 11 * s), 90_000L to 10 * s, 11 * s)
        assertTrue(hold)
        assertEquals(90_000L, shown!!.positionMs, "paused: the target, no added time")
    }

    @Test fun noGuardNoChange() {
        val t = track(42_000)
        assertEquals(t to false, Seek.reconcile(t, null, 5 * s))
        assertEquals(null to false, Seek.reconcile(null, 1L to 0L, 5 * s))
    }

    @Test fun readOnlyFlagCountsAsAChange() {
        assertFalse(track(1_000, canSeek = true).sameAs(track(1_000, canSeek = false)))
    }
}
