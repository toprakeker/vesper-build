package dev.toprak.vesper.media

import com.google.gson.JsonElement
import com.google.gson.JsonObject
import com.google.gson.JsonParser
import dev.toprak.vesper.Vesper
import net.minecraft.client.Minecraft
import java.io.BufferedReader
import java.io.File
import java.io.IOException
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.security.MessageDigest
import java.util.Base64

// ---------------------------------------------------------------------------------------------------------------
// Windows: our own tiny helper (native/vesper-media, Rust, ~140 KB) reads the system media session
// (GlobalSystemMediaTransportControlsSessionManager, i.e. the media flyout) and talks JSON lines over stdio.

internal class WindowsHelper private constructor(private val exe: File) : MediaBackend {
    override val name = "Windows media session"
    private var proc: Process? = null
    private var reader: BufferedReader? = null
    private var writer: OutputStreamWriter? = null

    companion object {
        private const val RESOURCE = "/assets/vesper/native/vesper-media-windows-x64.exe"

        fun create(): MediaBackend? {
            val arch = System.getProperty("os.arch", "").lowercase()
            // x64 build; Windows on ARM runs it under emulation
            if (arch !in setOf("amd64", "x86_64", "aarch64", "arm64")) return null
            val bytes = WindowsHelper::class.java.getResourceAsStream(RESOURCE)?.use { it.readAllBytes() } ?: return null
            val hash = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }.take(12)
            val dir = File(Minecraft.getInstance().gameDirectory, "vesper/bin").apply { mkdirs() }
            val exe = File(dir, "vesper-media-$hash.exe")
            if (!exe.isFile || exe.length() != bytes.size.toLong()) {
                val tmp = File(dir, exe.name + ".tmp")
                tmp.writeBytes(bytes)
                if (!tmp.renameTo(exe)) { exe.delete(); tmp.renameTo(exe) }
            }
            // older helper builds
            dir.listFiles { f -> f.name.startsWith("vesper-media-") && f.name != exe.name }?.forEach { it.delete() }
            return WindowsHelper(exe).also { it.ensure() }
        }
    }

    private fun ensure() {
        if (proc?.isAlive == true) return
        close()
        val p = ProcessBuilder(exe.path).redirectError(ProcessBuilder.Redirect.DISCARD).start()
        proc = p
        reader = BufferedReader(InputStreamReader(p.inputStream, Charsets.UTF_8))
        writer = OutputStreamWriter(p.outputStream, Charsets.UTF_8)
        val hello = readLine(4000) ?: throw IOException("helper didn't say hello")
        val o = JsonParser.parseString(hello).asJsonObject
        if (o.str("type") != "hello" || o.str("name") != "vesper-media") throw IOException("unexpected helper: $hello")
    }

    private fun readLine(timeoutMs: Long): String? {
        val r = reader ?: return null
        val end = System.nanoTime() + timeoutMs * 1_000_000
        while (!r.ready()) {
            if (proc?.isAlive != true || System.nanoTime() > end) return null
            Thread.sleep(8)
        }
        return r.readLine()
    }

    private fun request(cmd: String, timeoutMs: Long = 3000): JsonObject {
        ensure()
        val w = writer ?: throw IOException("helper not running")
        w.write(cmd); w.write("\n"); w.flush()
        val line = readLine(timeoutMs)
        if (line == null) { close(); throw IOException("helper timed out on '$cmd'") }
        return JsonParser.parseString(line).asJsonObject
    }

    override fun poll(): SystemTrack? {
        val o = request("poll")
        if (o.str("status") != "ok") return null
        return SystemTrack(
            app = prettyApp(o.str("app")),
            title = o.str("title"), artist = o.str("artist"), album = o.str("album"),
            playing = o.bool("playing"),
            positionMs = o.long("position_ms"), durationMs = o.long("duration_ms"),
            sampledAt = System.nanoTime(),
            canPrev = o.bool("can_prev"), canNext = o.bool("can_next"), canToggle = o.bool("can_toggle"),
            artId = o.get("art_id")?.takeIf { it.isJsonPrimitive }?.asString,
            // protocol 2+; an older helper has no can_seek and the bar stays read-only
            canSeek = o.bool("can_seek") && o.long("duration_ms") > 0,
        )
    }

    override fun command(cmd: MediaCommand): Boolean = when (cmd) {
        MediaCommand.TOGGLE -> request("toggle").bool("ok")
        MediaCommand.NEXT -> request("next").bool("ok")
        MediaCommand.PREV -> request("prev").bool("ok")
        MediaCommand.SEEK -> false
    }

    override fun seek(ms: Long): Boolean = request("seek ${ms.coerceAtLeast(0)}").bool("ok")

    override fun art(artId: String): ByteArray? {
        val o = request("art", 6000)
        if (o.get("art_id")?.takeIf { it.isJsonPrimitive }?.asString != artId) return null
        return runCatching { Base64.getDecoder().decode(o.str("data")) }.getOrNull()
    }

    override fun close() {
        val p = proc ?: return
        runCatching { writer?.write("quit\n"); writer?.flush() }
        runCatching { if (!p.waitFor(400, java.util.concurrent.TimeUnit.MILLISECONDS)) p.destroyForcibly() }
        proc = null; reader = null; writer = null
    }

    /** "Spotify.exe" -> "Spotify", "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic" -> "Media Player". */
    private fun prettyApp(id: String): String {
        val lower = id.lowercase()
        return when {
            "spotify" in lower -> "Spotify"
            "zunemusic" in lower || "mediaplayer" in lower -> "Media Player"
            "msedge" in lower -> "Microsoft Edge"
            "chrome" in lower -> "Chrome"
            "firefox" in lower || "308046b0af4a39cb" in lower -> "Firefox"
            "opera" in lower -> "Opera"
            "brave" in lower -> "Brave"
            "vlc" in lower -> "VLC"
            "applemusic" in lower || "itunes" in lower -> "Apple Music"
            "discord" in lower -> "Discord"
            else -> id.substringAfterLast('\\').substringAfterLast('!').removeSuffix(".exe").removeSuffix(".EXE")
                .substringBefore('_').ifBlank { "Media" }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Linux: MPRIS over the session D-Bus. busctl (systemd) answers in JSON, so no D-Bus library is bundled;
// playerctl is the fallback for systems without busctl.

internal class Mpris private constructor(private val busctl: String?, private val playerctl: String?) : MediaBackend {
    override val name = if (busctl != null) "MPRIS (busctl)" else "MPRIS (playerctl)"
    private var player: String? = null
    private var identity = ""
    private var listedAt = 0L
    private var lastArtUrl: String? = null
    private var trackId: String? = null
    private var lastPosUs = 0L

    companion object {
        fun create(): MediaBackend? {
            val hasBus = System.getenv("DBUS_SESSION_BUS_ADDRESS") != null ||
                System.getenv("XDG_RUNTIME_DIR")?.let { File(it, "bus").exists() } == true
            if (!hasBus) return null
            val b = Backends.onPath("busctl")
            val p = Backends.onPath("playerctl")
            if (b == null && p == null) return null
            return Mpris(b, p)
        }
        private const val PREFIX = "org.mpris.MediaPlayer2."
        private const val PATH = "/org/mpris/MediaPlayer2"
        private const val PLAYER = "org.mpris.MediaPlayer2.Player"
    }

    private fun bus(vararg args: String): List<JsonElement>? =
        Backends.run(busctl!!, "--user", "--json=short", *args)?.lines()?.filter { it.isNotBlank() }
            ?.mapNotNull { runCatching { JsonParser.parseString(it) }.getOrNull() }

    private fun players(): List<String> {
        val o = bus("call", "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames")
            ?.firstOrNull()?.asJsonObject ?: throw IOException("ListNames failed")
        val data = o.getAsJsonArray("data")?.get(0)?.asJsonArray ?: return emptyList()
        return data.map { it.asString }.filter { it.startsWith(PREFIX) }.sorted()
    }

    private fun status(name: String): String =
        bus("get-property", name, PATH, PLAYER, "PlaybackStatus")?.firstOrNull()?.asJsonObject?.str("data") ?: ""

    private fun choose() {
        val now = System.nanoTime()
        if (player != null && now - listedAt < 5_000_000_000L) return
        listedAt = now
        val all = players()
        val playing = all.firstOrNull { status(it) == "Playing" }
        val next = playing ?: player?.takeIf { it in all } ?: all.firstOrNull()
        if (next != player) {
            player = next
            identity = next?.let { n ->
                bus("get-property", n, PATH, "org.mpris.MediaPlayer2", "Identity")?.firstOrNull()?.asJsonObject?.str("data")
            }?.ifBlank { null } ?: next?.removePrefix(PREFIX)?.substringBefore('.')?.replaceFirstChar(Char::titlecase) ?: ""
        }
    }

    override fun poll(): SystemTrack? = if (busctl != null) pollBusctl() else pollPlayerctl()

    private fun pollBusctl(): SystemTrack? {
        choose()
        val name = player ?: return null
        // a player missing one property fails the whole call: fall back to fewer
        val props = bus("get-property", name, PATH, PLAYER, "PlaybackStatus", "Metadata", "Position", "CanGoNext", "CanGoPrevious", "CanControl", "CanSeek")
            ?: bus("get-property", name, PATH, PLAYER, "PlaybackStatus", "Metadata", "Position", "CanGoNext", "CanGoPrevious", "CanControl")
            ?: bus("get-property", name, PATH, PLAYER, "PlaybackStatus", "Metadata")
        if (props == null) { listedAt = 0; player = null; return null }
        val status = props.getOrNull(0)?.asJsonObject?.str("data") ?: ""
        val meta = props.getOrNull(1)?.asJsonObject?.getAsJsonObject("data") ?: JsonObject()
        fun m(key: String): JsonElement? = meta.getAsJsonObject(key)?.get("data")
        fun text(key: String): String = m(key)?.let { if (it.isJsonArray) it.asJsonArray.joinToString(", ") { a -> a.asString } else it.asString } ?: ""
        val title = text("xesam:title")
        val artist = text("xesam:artist")
        if (title.isBlank() && artist.isBlank()) return null
        val lengthUs = m("mpris:length")?.let { runCatching { it.asLong }.getOrNull() } ?: 0L
        val posUs = props.getOrNull(2)?.asJsonObject?.get("data")?.let { runCatching { it.asLong }.getOrNull() } ?: 0L
        val canNext = props.getOrNull(3)?.asJsonObject?.get("data")?.asBoolean ?: true
        val canPrev = props.getOrNull(4)?.asJsonObject?.get("data")?.asBoolean ?: true
        val canCtl = props.getOrNull(5)?.asJsonObject?.get("data")?.asBoolean ?: true
        val canSeek = props.getOrNull(6)?.asJsonObject?.get("data")?.let { runCatching { it.asBoolean }.getOrNull() } ?: false
        trackId = m("mpris:trackid")?.let { runCatching { it.asString }.getOrNull() }
        lastPosUs = posUs
        lastArtUrl = text("mpris:artUrl").ifBlank { null }
        val album = text("xesam:album")
        return SystemTrack(
            app = identity, title = title, artist = artist, album = album,
            playing = status == "Playing", positionMs = posUs / 1000, durationMs = lengthUs / 1000, sampledAt = System.nanoTime(),
            canPrev = canPrev && canCtl, canNext = canNext && canCtl, canToggle = canCtl,
            artId = lastArtUrl?.takeIf { it.startsWith("file://") }?.let { "$name|$it" },
            canSeek = canSeek && canCtl && lengthUs > 0,
        )
    }

    private fun pollPlayerctl(): SystemTrack? {
        val fmt = "{{status}}\t{{playerName}}\t{{title}}\t{{artist}}\t{{album}}\t{{position}}\t{{mpris:length}}\t{{mpris:artUrl}}"
        val line = Backends.run(playerctl!!, "metadata", "--format", fmt)?.trim() ?: return null
        val f = line.split('\t')
        if (f.size < 7 || (f[2].isBlank() && f[3].isBlank())) return null
        lastArtUrl = f.getOrNull(7)?.ifBlank { null }
        return SystemTrack(
            app = f[1].replaceFirstChar(Char::titlecase), title = f[2], artist = f[3], album = f[4],
            playing = f[0] == "Playing", positionMs = (f[5].toLongOrNull() ?: 0) / 1000, durationMs = (f[6].toLongOrNull() ?: 0) / 1000,
            sampledAt = System.nanoTime(), canPrev = true, canNext = true, canToggle = true,
            artId = lastArtUrl?.takeIf { it.startsWith("file://") }?.let { "${f[1]}|$it" },
            // playerctl doesn't expose CanSeek: a known length is the best hint (a refused seek is harmless)
            canSeek = (f[6].toLongOrNull() ?: 0) > 0,
        )
    }

    override fun command(cmd: MediaCommand): Boolean {
        if (busctl != null) {
            val name = player ?: return false
            val method = when (cmd) { MediaCommand.TOGGLE -> "PlayPause"; MediaCommand.NEXT -> "Next"; MediaCommand.PREV -> "Previous"; MediaCommand.SEEK -> return false }
            listedAt = System.nanoTime() // keep this player selected right after a command
            return Backends.run(busctl, "--user", "call", name, PATH, PLAYER, method) != null
        }
        val verb = when (cmd) { MediaCommand.TOGGLE -> "play-pause"; MediaCommand.NEXT -> "next"; MediaCommand.PREV -> "previous"; MediaCommand.SEEK -> return false }
        return Backends.run(playerctl!!, verb) != null
    }

    /**
     * MPRIS SetPosition(trackId, µs) when the player names its track (the spec ignores a SetPosition for another
     * track, so a seek can never jump songs); otherwise a relative Seek(offset µs) from the last polled position.
     * `--` keeps busctl from reading a negative offset as an option.
     */
    override fun seek(ms: Long): Boolean {
        val us = ms.coerceAtLeast(0) * 1000
        if (busctl != null) {
            val name = player ?: return false
            listedAt = System.nanoTime()
            val tid = trackId?.takeIf { it.startsWith("/") && it != "/org/mpris/MediaPlayer2/TrackList/NoTrack" }
            return if (tid != null) Backends.run(busctl, "--user", "--", "call", name, PATH, PLAYER, "SetPosition", "ox", tid, us.toString()) != null
            else Backends.run(busctl, "--user", "--", "call", name, PATH, PLAYER, "Seek", "x", (us - lastPosUs).toString()) != null
        }
        return Backends.run(playerctl!!, "position", String.format(java.util.Locale.ROOT, "%.3f", ms.coerceAtLeast(0) / 1000.0)) != null
    }

    /** Local artwork only (file://). http(s) art URLs are skipped: Vesper makes no network calls for media. */
    override fun art(artId: String): ByteArray? {
        val url = artId.substringAfter('|')
        if (!url.startsWith("file://")) return null
        val f = runCatching { File(java.net.URI(url)) }.getOrNull() ?: return null
        return if (f.isFile && f.length() in 1..(4L shl 20)) f.readBytes() else null
    }

    override fun close() {}
}

// ---------------------------------------------------------------------------------------------------------------
// macOS: Apple's MediaRemote is private, so only if the user installed nowplaying-cli (Homebrew). Otherwise the
// system source is simply hidden.

internal class NowPlayingCli private constructor(private val cli: String) : MediaBackend {
    override val name = "nowplaying-cli"

    companion object {
        fun create(): MediaBackend? =
            Backends.onPath("nowplaying-cli", listOf("/opt/homebrew/bin", "/usr/local/bin"))?.let { NowPlayingCli(it) }
    }

    override fun poll(): SystemTrack? {
        val out = Backends.run(cli, "get", "title", "artist", "album", "playbackRate", "duration", "elapsedTime") ?: return null
        val v = out.lines().map { it.trim().takeUnless { s -> s == "null" || s == "(null)" } ?: "" }
        val title = v.getOrElse(0) { "" }; val artist = v.getOrElse(1) { "" }
        if (title.isBlank() && artist.isBlank()) return null
        val rate = v.getOrElse(3) { "" }.toDoubleOrNull() ?: 0.0
        val album = v.getOrElse(2) { "" }
        return SystemTrack(
            app = "", title = title, artist = artist, album = album, playing = rate > 0.0,
            positionMs = ((v.getOrElse(5) { "" }.toDoubleOrNull() ?: 0.0) * 1000).toLong(),
            durationMs = ((v.getOrElse(4) { "" }.toDoubleOrNull() ?: 0.0) * 1000).toLong(),
            sampledAt = System.nanoTime(), canPrev = true, canNext = true, canToggle = true,
            artId = "$title|$artist|$album",
        )
    }

    override fun command(cmd: MediaCommand): Boolean =
        Backends.run(cli, when (cmd) { MediaCommand.TOGGLE -> "togglePlayPause"; MediaCommand.NEXT -> "next"; MediaCommand.PREV -> "previous"; MediaCommand.SEEK -> return false }) != null

    override fun art(artId: String): ByteArray? =
        Backends.run(cli, "get", "artworkData", timeoutMs = 3000)?.trim()?.takeIf { it.isNotEmpty() && it != "null" }
            ?.let { runCatching { Base64.getMimeDecoder().decode(it) }.getOrNull() }

    override fun close() {}
}

private fun JsonObject.str(k: String): String = get(k)?.takeIf { it.isJsonPrimitive }?.asString ?: ""
private fun JsonObject.bool(k: String): Boolean = get(k)?.takeIf { it.isJsonPrimitive }?.asBoolean ?: false
private fun JsonObject.long(k: String): Long = get(k)?.takeIf { it.isJsonPrimitive }?.asLong ?: 0L
