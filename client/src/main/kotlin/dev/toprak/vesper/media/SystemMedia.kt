package dev.toprak.vesper.media

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import dev.toprak.vesper.Vesper
import net.minecraft.client.Minecraft
import org.polyfrost.compose.backend.PolyImageBitmap
import org.polyfrost.compose.render.PolyBitmap
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** One background thread for every slow media task (helper I/O, file reads, art decoding). Never the render thread. */
internal object MediaThread {
    private val pool = Executors.newSingleThreadExecutor { r -> Thread(r, "Vesper-Media-IO").apply { isDaemon = true; priority = Thread.MIN_PRIORITY } }
    fun submit(task: () -> Unit) { runCatching { pool.execute { runCatching(task) } } }
}

/** What the operating system says is playing (Spotify, a browser tab, ...). */
data class SystemTrack(
    val app: String,
    val title: String,
    val artist: String,
    val album: String,
    val playing: Boolean,
    val positionMs: Long,
    val durationMs: Long,
    /** System.nanoTime() when [positionMs] was sampled: the UI extrapolates while playing. */
    val sampledAt: Long,
    val canPrev: Boolean,
    val canNext: Boolean,
    val canToggle: Boolean,
    val artId: String?,
    /** The player accepts a new position (the bar is seekable); false = the bar is read-only. */
    val canSeek: Boolean = false,
) {
    fun positionAt(now: Long = System.nanoTime()): Long {
        val p = if (playing) positionMs + (now - sampledAt) / 1_000_000 else positionMs
        return if (durationMs > 0) p.coerceIn(0, durationMs) else p.coerceAtLeast(0)
    }

    /** Same song, ignoring the moving position. */
    fun sameAs(o: SystemTrack?) = o != null && app == o.app && title == o.title && artist == o.artist && album == o.album &&
        playing == o.playing && durationMs == o.durationMs && canPrev == o.canPrev && canNext == o.canNext && artId == o.artId &&
        canSeek == o.canSeek
}

/** SEEK carries no target: the newest one waits in [SystemMedia]'s pending slot (a drag sends many, one counts). */
enum class MediaCommand { TOGGLE, NEXT, PREV, SEEK }

/** A platform source of "now playing". All calls happen on the poller thread and may block it (never the game). */
internal interface MediaBackend {
    val name: String
    /** null = nothing playing. Throws when the backend itself broke (the poller backs off). */
    fun poll(): SystemTrack?
    fun command(cmd: MediaCommand): Boolean
    /** Moves the playback position to [ms] from the start of the track. */
    fun seek(ms: Long): Boolean = false
    /** Artwork bytes for [artId] (local only: no network, ever). */
    fun art(artId: String): ByteArray?
    fun close()
}

/**
 * Polls the system media session about once a second on its own daemon thread while the menu is open, and
 * publishes the result to Compose state on the client thread. Fails silently: an unavailable or broken backend
 * just leaves [track] null (the widget hides the system source). No network calls.
 */
object SystemMedia {
    var track by mutableStateOf<SystemTrack?>(null)
        private set
    var art by mutableStateOf<Pair<String, ImageBitmap>?>(null)
        private set
    /** False once we know this platform has no usable backend. */
    var supported by mutableStateOf(true)
        private set

    private val commands = LinkedBlockingQueue<MediaCommand>()
    private val pendingSeek = java.util.concurrent.atomic.AtomicLong(-1)
    /** Target + System.nanoTime() of the last seek: polls that still report the old spot are overruled briefly. */
    private var seekGuard: Pair<Long, Long>? = null
    private val running = AtomicBoolean(false)
    private var thread: Thread? = null
    @Volatile private var backend: MediaBackend? = null
    private var givenUp = false

    fun start() {
        if (givenUp || !running.compareAndSet(false, true)) return
        thread = Thread(::loop, "Vesper-Media").apply { isDaemon = true; priority = Thread.MIN_PRIORITY; start() }
    }

    /** Stops polling (the helper process is kept for the next visit, it idles at 0% CPU). */
    fun stop() { running.set(false); thread?.interrupt(); thread = null }

    fun send(cmd: MediaCommand) { if (running.get()) commands.offer(cmd) }

    /**
     * Seeks the current track (client thread). The bar shows the target at once; the player gets it from the
     * poller thread, and for [Seek.GUARD_MS] a poll that still reports the old position is overruled ([Seek.reconcile]).
     */
    fun seek(ms: Long) {
        val t = track ?: return
        if (!t.canSeek || !running.get()) return
        val target = if (t.durationMs > 0) ms.coerceIn(0, t.durationMs) else ms.coerceAtLeast(0)
        val now = System.nanoTime()
        track = t.copy(positionMs = target, sampledAt = now)
        seekGuard = target to now
        pendingSeek.set(target)
        commands.offer(MediaCommand.SEEK)
    }

    fun shutdown() { stop(); backend?.let { b -> MediaThread.submit { b.close() } }; backend = null }

    private fun publish(t: SystemTrack?) {
        val mc = Minecraft.getInstance()
        mc.execute {
            val (shown, hold) = Seek.reconcile(t, seekGuard, System.nanoTime())
            if (!hold) seekGuard = null
            if (shown != track) track = shown
        }
    }

    private fun loop() {
        var failures = 0
        var lastArt: String? = art?.first
        while (running.get()) {
            val b = backend ?: Backends.pick().also { backend = it }
            if (b == null) {
                givenUp = true; running.set(false)
                Minecraft.getInstance().execute { supported = false; track = null }
                Vesper.log.info("System media: no backend on this platform (Linux: MPRIS over busctl/playerctl, macOS: nowplaying-cli); the music widget stays hidden")
                return
            }
            try {
                val cmd = commands.poll(if (failures == 0) 1000L else (1000L shl failures.coerceAtMost(5)), TimeUnit.MILLISECONDS)
                if (!running.get()) break
                if (cmd != null) {
                    if (cmd == MediaCommand.SEEK) {
                        commands.removeIf { it == MediaCommand.SEEK }
                        val ms = pendingSeek.getAndSet(-1)
                        if (ms >= 0 && !b.seek(ms)) Vesper.log.info("System media ({}): seek to {} ms was refused", b.name, ms)
                    } else b.command(cmd)
                    Thread.sleep(180) // let the player apply it before re-reading
                }
                val t = b.poll()
                failures = 0
                publish(t)
                val id = t?.artId
                if (id != lastArt) {
                    lastArt = id
                    val img = id?.let { b.art(it) }?.let { decodeArt(it) }
                    Minecraft.getInstance().execute { art = if (id != null && img != null) id to img else null }
                }
            } catch (_: InterruptedException) {
                break
            } catch (e: Throwable) {
                failures++
                if (failures == 1) Vesper.log.info("System media ({}) didn't answer: {}", b.name, e.toString())
                if (failures >= 6) {
                    runCatching { b.close() }
                    backend = null
                    publish(null)
                    if (failures >= 12) { givenUp = true; running.set(false); Minecraft.getInstance().execute { supported = false }; return }
                }
            }
        }
    }

    /** Album art, downscaled to 192 px so a 3000 px cover costs nothing to draw. */
    private fun decodeArt(bytes: ByteArray): ImageBitmap? = runCatching {
        runCatching { PolyBitmap.registerImageReaders() }
        val src = javax.imageio.ImageIO.read(java.io.ByteArrayInputStream(bytes)) ?: return null
        val side = 192
        val scale = minOf(1.0, side.toDouble() / maxOf(src.width, src.height))
        val w = (src.width * scale).toInt().coerceAtLeast(1); val h = (src.height * scale).toInt().coerceAtLeast(1)
        val dst = java.awt.image.BufferedImage(w, h, java.awt.image.BufferedImage.TYPE_INT_ARGB)
        val g = dst.createGraphics()
        g.setRenderingHint(java.awt.RenderingHints.KEY_INTERPOLATION, java.awt.RenderingHints.VALUE_INTERPOLATION_BILINEAR)
        g.setRenderingHint(java.awt.RenderingHints.KEY_RENDERING, java.awt.RenderingHints.VALUE_RENDER_QUALITY)
        g.drawImage(src, 0, 0, w, h, null); g.dispose()
        PolyImageBitmap(PolyBitmap.fromAwt(dst))
    }.getOrNull()
}

internal object Backends {
    private val readers = Executors.newCachedThreadPool { r -> Thread(r, "Vesper-Media-Read").apply { isDaemon = true } }
    private val os = System.getProperty("os.name", "").lowercase()

    fun pick(): MediaBackend? = runCatching {
        when {
            os.contains("win") -> WindowsHelper.create()
            os.contains("mac") -> NowPlayingCli.create()
            else -> Mpris.create()
        }
    }.onFailure { Vesper.log.info("System media backend unavailable: {}", it.toString()) }.getOrNull()

    /** Runs a short command with a hard timeout; output or null. Background thread only. */
    fun run(vararg cmd: String, timeoutMs: Long = 1500): String? {
        val p = runCatching { ProcessBuilder(*cmd).redirectErrorStream(false).redirectError(ProcessBuilder.Redirect.DISCARD).start() }.getOrNull() ?: return null
        return try {
            p.outputStream.close()
            // read on a side thread so a hung process can't hold us past the timeout
            val out = java.util.concurrent.CompletableFuture.supplyAsync({ p.inputStream.readNBytes(8 shl 20) }, readers)
            val bytes = out.get(timeoutMs, TimeUnit.MILLISECONDS)
            if (!p.waitFor(200, TimeUnit.MILLISECONDS) || p.exitValue() != 0) null else String(bytes, Charsets.UTF_8)
        } catch (_: Exception) {
            null
        } finally { if (p.isAlive) p.destroyForcibly() }
    }

    fun onPath(name: String, extra: List<String> = emptyList()): String? {
        val dirs = (System.getenv("PATH") ?: "").split(java.io.File.pathSeparator) + extra
        return dirs.map { java.io.File(it, name) }.firstOrNull { it.isFile && it.canExecute() }?.path
    }
}
