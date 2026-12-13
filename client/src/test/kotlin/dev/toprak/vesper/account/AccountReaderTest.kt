package dev.toprak.vesper.account

import java.io.File
import java.nio.file.Files
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Fixtures: tools/make-appdb-fixture.py (synthetic Modrinth App databases, fake tokens). */
class AccountReaderTest {
    private fun fixture(name: String): File {
        // copy to a temp dir so the test also proves nothing is written next to the database
        val dir = Files.createTempDirectory("vesper-appdb").toFile()
        for (ext in listOf("", "-wal")) {
            val res = javaClass.getResourceAsStream("/appdb/$name$ext") ?: continue
            File(dir, name + ext).outputStream().use { res.copyTo(it) }
        }
        return File(dir, name)
    }

    @Test fun readsModrinthSchema() {
        val db = fixture("modrinth-app.sqlite")
        val accounts = ModrinthApp.read(db)
        assertEquals(listOf("VesperFresh", "VesperExpired", "VesperLongToken"), accounts.map { it.name })
        val fresh = accounts[0]
        assertEquals(UUID.fromString("11111111-2222-3333-4444-555555555555"), fresh.uuid)
        assertTrue(fresh.active)
        assertFalse(fresh.expired)
        assertTrue(accounts[1].expired)
        assertTrue(fresh.token!!.reveal().startsWith("ey"))
        // the 6 KB token spans overflow pages
        assertTrue(accounts[2].token!!.length > 6000)
        assertEquals(Account.Source.MODRINTH, fresh.source)
        // nothing was created next to the database (no -shm/-wal/journal)
        assertEquals(listOf("modrinth-app.sqlite"), db.parentFile.list()!!.sorted())
    }

    @Test fun tokensNeverPrint() {
        val a = ModrinthApp.read(fixture("modrinth-app.sqlite"))[0]
        val t = a.token!!
        assertFalse(t.toString().contains(t.reveal().take(8)))
        assertFalse(a.toString().contains(t.reveal().take(8)))
        assertTrue(t.toString().startsWith("<redacted len="))
    }

    @Test fun refreshTokenIsNeverDecoded() {
        SqliteReader.open(fixture("modrinth-app.sqlite")).use { r ->
            val t = r.table("minecraft_users")!!
            assertEquals(listOf("uuid", "active", "username", "access_token", "refresh_token", "expires"), t.columns)
            val rows = r.rows(t, listOf("username"))
            assertTrue(rows.all { it.keys == setOf("username") })
        }
    }

    @Test fun interiorPages() {
        val accounts = ModrinthApp.read(fixture("many-users.sqlite"))
        assertEquals(603, accounts.size)
        assertEquals("User0599", accounts.last().name)
        assertEquals(accounts.size, accounts.map { it.uuid }.toSet().size)
    }

    @Test fun walCommittedFramesWinAndUncommittedAreIgnored() {
        val db = fixture("wal.sqlite")
        val names = ModrinthApp.read(db).associateBy { it.name }
        assertNotNull(names["OnlyInWal"], "row only in the WAL must be read")
        assertNull(names["Uncommitted"])
        // the expiry UPDATE lives in the WAL too
        assertTrue(names["VesperExpired"]!!.expiresAt < System.currentTimeMillis() / 1000 - 3600)
        // without the WAL the base file only knows two accounts
        File(db.path + "-wal").delete()
        assertEquals(setOf("VesperFresh", "VesperExpired"), ModrinthApp.read(db).map { it.name }.toSet())
    }

    @Test fun jwtExpiryAndPaths() {
        assertNull(ModrinthApp.jwtClaim("not-a-jwt", "exp"))
        assertEquals(0L, ModrinthApp.effectiveExpiry(0, "nope"))
        assertEquals(UUID.fromString("069a79f4-44e9-4726-a5be-fca90e38aaf5"), ModrinthApp.parseUuid("069a79f444e94726a5befca90e38aaf5"))
        val win = ModrinthApp.candidates(mapOf("APPDATA" to "C:\\Users\\t\\AppData\\Roaming"), "C:\\Users\\t", "windows 11")
        assertTrue(win.single().path.replace('\\', '/').endsWith("Roaming/ModrinthApp/app.db"))
        val mac = ModrinthApp.candidates(emptyMap(), "/Users/t", "mac os x")
        assertEquals("/Users/t/Library/Application Support/ModrinthApp/app.db", mac.single().path)
        val linux = ModrinthApp.candidates(emptyMap(), "/home/t", "linux")
        assertEquals("/home/t/.local/share/ModrinthApp/app.db", linux.first().path)
        val theseus = ModrinthApp.candidates(mapOf("THESEUS_CONFIG_DIR" to "/x"), "/home/t", "linux")
        assertEquals("/x/app.db", theseus.first().path)
    }

    @Test fun rejectsNonSqlite() {
        val f = Files.createTempFile("x", ".db").toFile().apply { writeText("hello, not a database".padEnd(200, '!')) }
        val e = runCatching { ModrinthApp.read(f) }.exceptionOrNull()
        assertTrue(e is SqliteFormatException)
    }
}
