package dev.toprak.vesper.media

/** Seek bar math, kept free of Compose and Minecraft so it is unit-tested on the plain JVM. */
object Seek {
    /** How long after a seek a poll that still reports the old spot is overruled. */
    const val GUARD_MS = 2500L

    /** Bar position (0..1) under the pointer at [x] px of a bar [width] px wide. */
    fun fraction(x: Float, width: Float): Float = if (width <= 0f || x.isNaN()) 0f else (x / width).coerceIn(0f, 1f)

    /** Milliseconds a fraction of the bar stands for, in whole seconds like the clock beside it. */
    fun target(frac: Float, durationMs: Long): Long =
        if (durationMs <= 0) 0L else ((frac.coerceIn(0f, 1f) * durationMs).toLong() / 1000L * 1000L).coerceIn(0L, durationMs)

    /**
     * What the bar shows after a poll while a seek may still be on its way: [guard] = target ms + System.nanoTime()
     * of the seek. A poll within 1.5 s of where the seek should be by now ends the guard; one that still reports the
     * old position is replaced by the expected spot until [GUARD_MS] passed. Returns (track to show, guard still on).
     */
    fun reconcile(polled: SystemTrack?, guard: Pair<Long, Long>?, now: Long): Pair<SystemTrack?, Boolean> {
        if (polled == null || guard == null) return polled to false
        val age = (now - guard.second) / 1_000_000
        if (age > GUARD_MS) return polled to false
        val expected = guard.first + if (polled.playing) age else 0
        val off = kotlin.math.abs(polled.positionAt(now) - expected)
        if (off <= 1500) return polled to false
        return polled.copy(positionMs = expected, sampledAt = now) to true
    }
}
