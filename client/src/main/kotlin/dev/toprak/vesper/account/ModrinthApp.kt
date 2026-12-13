package dev.toprak.vesper.account

import java.io.File
import java.util.Base64
import java.util.UUID

/**
 * A Minecraft access token held in memory only. `toString()` never shows it (logs, crash reports, debuggers'
 * toString); [reveal] is called in exactly one place: building the game's session (see [SessionSwitcher]).
 */
class SecretToken(value: String) {
    private val chars: CharArray = value.toCharArray()
    val length: Int get() = chars.size
    fun reveal(): String = String(chars)
    fun wipe() = chars.fill('\u0000')
    override fun toString() = "<redacted len=${chars.size}>"
}

/** One Minecraft account found on this computer. */
class Account(
    val uuid: UUID,
    val name: String,
    val source: Source,
    /** Null for the account the game was launched with (its token stays inside the game's own session object). */
    val token: SecretToken?,
    /** Unix seconds; 0 = unknown. */
    val expiresAt: Long,
    /** Selected in the Modrinth App. */
    val active: Boolean = false,
) {
    enum class Source(val label: String) { LAUNCH("Signed in now"), MODRINTH("Modrinth App"), OFFLINE("Offline (test)") }

    val expired: Boolean get() = expiresAt in 1..(System.currentTimeMillis() / 1000 + ModrinthApp.MIN_LEFT_S)
    fun minutesLeft(): Long = if (expiresAt <= 0) Long.MAX_VALUE else (expiresAt - System.currentTimeMillis() / 1000) / 60
    override fun toString() = "Account($name, $uuid, $source, token=$token)"
}

/**
 * The accounts the Modrinth App keeps (docs/LOGIN-DECISION.md): table `minecraft_users` of its `app.db`, read
 * read-only with [SqliteReader]. Only uuid, username, access_token, expires and active are decoded; the refresh
 * token column is skipped and never becomes a string. Nothing is ever written and no Microsoft endpoint is
 * called: an expired token means "open the Vesper launcher to refresh" (it restarts the Modrinth App, which
 * refreshes on start).
 */
object ModrinthApp {
    /** Refuse tokens with less than 10 minutes left (same rule as the launcher). */
    const val MIN_LEFT_S = 600L

    fun candidates(env: Map<String, String> = System.getenv(), home: String = System.getProperty("user.home"),
                   os: String = System.getProperty("os.name", "").lowercase()): List<File> {
        val out = ArrayList<File>()
        env["THESEUS_CONFIG_DIR"]?.takeIf { it.isNotBlank() }?.let { out += File(it, "app.db") }
        when {
            os.contains("win") -> env["APPDATA"]?.let { out += File(it, "ModrinthApp/app.db") }
            os.contains("mac") || os.contains("darwin") -> out += File(home, "Library/Application Support/ModrinthApp/app.db")
            else -> {
                val xdg = env["XDG_DATA_HOME"]?.takeIf { it.isNotBlank() } ?: "$home/.local/share"
                out += File(xdg, "ModrinthApp/app.db")
                out += File(home, ".var/app/com.modrinth.ModrinthApp/data/ModrinthApp/app.db")
            }
        }
        return out
    }

    fun find(): File? = System.getProperty("vesper.accounts.appdb")?.let(::File)?.takeIf { it.isFile } ?: candidates().firstOrNull { it.isFile }

    /** All accounts in [db]. Read twice and compared, so a write landing mid-read is never returned. */
    fun read(db: File): List<Account> {
        var last: List<Row>? = null
        repeat(3) {
            val rows = readOnce(db)
            if (last != null && same(last!!, rows)) return rows.map { it.toAccount() }
            last = rows
        }
        return last!!.map { it.toAccount() }
    }

    private class Row(val uuid: String, val name: String, val token: String, val expires: Long, val active: Boolean) {
        fun toAccount() = Account(parseUuid(uuid), name, Account.Source.MODRINTH, SecretToken(token), effectiveExpiry(expires, token), active)
    }

    private fun same(a: List<Row>, b: List<Row>) = a.size == b.size && a.zip(b).all { (x, y) ->
        x.uuid == y.uuid && x.expires == y.expires && x.token.length == y.token.length && x.token.hashCode() == y.token.hashCode()
    }

    private fun readOnce(db: File): List<Row> = SqliteReader.open(db).use { r ->
        val t = r.table("minecraft_users") ?: throw SqliteFormatException("no minecraft_users table (Modrinth App schema changed?)")
        r.rows(t, listOf("uuid", "username", "access_token", "expires", "active")).mapNotNull { m ->
            val uuid = m["uuid"] as? String ?: return@mapNotNull null
            Row(uuid, m["username"] as? String ?: "?", m["access_token"] as? String ?: "", (m["expires"] as? Number)?.toLong() ?: 0L,
                (m["active"] as? Number)?.toLong() == 1L)
        }
    }

    fun parseUuid(s: String): UUID = if (s.length == 32) UUID.fromString(s.replaceFirst(Regex("(\\w{8})(\\w{4})(\\w{4})(\\w{4})(\\w{12})"), "$1-$2-$3-$4-$5")) else UUID.fromString(s)

    /** min(`expires` column, JWT `exp`), whichever is known. */
    fun effectiveExpiry(expiresCol: Long, token: String): Long {
        val jwt = jwtClaim(token, "exp")
        return listOf(expiresCol, jwt ?: 0L).filter { it > 0 }.minOrNull() ?: 0L
    }

    /** A numeric claim of a JWT payload, without verifying it (it is only used to know when it expires). */
    fun jwtClaim(token: String, claim: String): Long? = runCatching {
        val parts = token.split('.')
        if (parts.size < 2) return null
        val json = String(Base64.getUrlDecoder().decode(parts[1].padEnd((parts[1].length + 3) / 4 * 4, '=')), Charsets.UTF_8)
        Regex("\"" + Regex.escape(claim) + "\"\\s*:\\s*(\\d+)").find(json)?.groupValues?.get(1)?.toLong()
    }.getOrNull()
}
