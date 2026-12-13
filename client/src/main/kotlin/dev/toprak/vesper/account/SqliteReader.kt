package dev.toprak.vesper.account

import java.io.File
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * A small, strictly read-only SQLite reader (file format 3, including a write-ahead log), enough to scan one
 * table. Minecraft ships no SQLite driver and bundling one (with natives) for a single SELECT is not worth it.
 *
 * It never writes, never creates `-shm`/`-wal` files and takes no locks: the database and its WAL are opened
 * with plain read access. Pages are taken from the WAL when it holds a committed newer copy (frames are only
 * trusted up to the last commit frame whose salts and cumulative checksums verify, exactly like SQLite's own
 * WAL recovery), otherwise from the database file. Because no lock is taken, the caller reads twice and
 * compares (see [ModrinthApp]) to be safe against a checkpoint running at the same moment.
 *
 * Supported: table b-trees (rowid tables) and index b-trees (WITHOUT ROWID tables), overflow pages, UTF-8/16
 * text. Records with fewer columns than the schema (ALTER TABLE ADD COLUMN) read the missing ones as null.
 */
class SqliteReader private constructor(private val db: RandomAccessFile, private val walPages: Map<Int, ByteArray>, val pageSize: Int,
                                       private val reserved: Int, private val encoding: Int) : AutoCloseable {
    private val usable get() = pageSize - reserved

    override fun close() = db.close()

    fun page(n: Int): ByteArray {
        walPages[n]?.let { return it }
        val b = ByteArray(pageSize)
        synchronized(db) {
            db.seek((n - 1).toLong() * pageSize)
            db.readFully(b)
        }
        return b
    }

    class Table(val name: String, val rootPage: Int, val columns: List<String>, val withoutRowid: Boolean, val rowidAlias: Int)

    fun table(name: String): Table? {
        var found: Table? = null
        scan(1, withoutRowid = false, wanted = null) { _, v ->
            if (v.getOrNull(0) == "table" && (v.getOrNull(1) as? String).equals(name, ignoreCase = true)) {
                val sql = v.getOrNull(4) as? String ?: ""
                val cols = parseColumns(sql)
                val alias = cols.indexOfFirst { (_, decl) -> decl.uppercase().replace(Regex("\\s+"), " ").let { it.startsWith("INTEGER") && "PRIMARY KEY" in it } }
                found = Table(name, (v[3] as Long).toInt(), cols.map { it.first }, sql.uppercase().contains("WITHOUT ROWID"), alias)
                false
            } else true
        }
        return found
    }

    /** Reads every row of [t]; only the [columns] asked for are decoded (others are skipped, never turned into strings). */
    fun rows(t: Table, columns: List<String>): List<Map<String, Any?>> {
        val idx = columns.map { c -> t.columns.indexOfFirst { it.equals(c, ignoreCase = true) } }
        if (idx.any { it < 0 }) throw SqliteFormatException("table ${t.name} has no column ${columns[idx.indexOf(-1)]}")
        val out = ArrayList<Map<String, Any?>>()
        scan(t.rootPage, t.withoutRowid, idx.toSet()) { rowid, v ->
            out += columns.indices.associate { i ->
                val c = idx[i]
                columns[i] to (if (c == t.rowidAlias) rowid else v.getOrNull(c))
            }
            true
        }
        return out
    }

    // ------------------------------------------------------------------------------------------ b-tree walk

    /** Visits records in key order; [visit] returns false to stop. */
    private fun scan(root: Int, withoutRowid: Boolean, wanted: Set<Int>?, visit: (Long, List<Any?>) -> Boolean) {
        val stack = ArrayDeque<Int>().apply { add(root) }
        var guard = 0
        // depth-first, children in order: push in reverse
        fun walk(pageNo: Int): Boolean {
            if (++guard > 1_000_000) throw SqliteFormatException("b-tree loop")
            val p = page(pageNo)
            val h = if (pageNo == 1) 100 else 0
            val type = p[h].toInt() and 0xFF
            val cells = u16(p, h + 3)
            val interior = type == 0x05 || type == 0x02
            val ptrBase = h + if (interior) 12 else 8
            for (i in 0 until cells) {
                val off = u16(p, ptrBase + i * 2)
                when (type) {
                    0x0D -> { // table leaf
                        var o = off
                        val (size, n1) = varint(p, o); o += n1
                        val (rowid, n2) = varint(p, o); o += n2
                        val payload = payload(p, o, size.toInt(), table = true)
                        if (!visit(rowid, record(payload, wanted))) return false
                    }
                    0x05 -> { // table interior: left child, key
                        if (!walk(u32(p, off))) return false
                    }
                    0x0A -> { // index leaf (WITHOUT ROWID rows)
                        var o = off
                        val (size, n1) = varint(p, o); o += n1
                        val payload = payload(p, o, size.toInt(), table = false)
                        if (withoutRowid && !visit(0L, record(payload, wanted))) return false
                    }
                    0x02 -> {
                        if (!walk(u32(p, off))) return false
                        if (withoutRowid) {
                            var o = off + 4
                            val (size, n1) = varint(p, o); o += n1
                            if (!visit(0L, record(payload(p, o, size.toInt(), table = false), wanted))) return false
                        }
                    }
                    else -> throw SqliteFormatException("unexpected page type $type on page $pageNo")
                }
            }
            if (interior) return walk(u32(p, h + 8))
            return true
        }
        walk(stack.first())
    }

    private fun payload(p: ByteArray, start: Int, size: Int, table: Boolean): ByteArray {
        val u = usable
        val x = if (table) u - 35 else ((u - 12) * 64 / 255) - 23
        if (size <= x) return p.copyOfRange(start, start + size)
        val m = ((u - 12) * 32 / 255) - 23
        val k = m + ((size - m) % (u - 4))
        val local = if (k <= x) k else m
        val out = ByteArray(size)
        System.arraycopy(p, start, out, 0, local)
        var next = u32(p, start + local)
        var got = local
        var guard = 0
        while (got < size && next != 0) {
            if (++guard > 100_000) throw SqliteFormatException("overflow loop")
            val op = page(next)
            val n = minOf(u - 4, size - got)
            System.arraycopy(op, 4, out, got, n)
            got += n
            next = u32(op, 0)
        }
        if (got < size) throw SqliteFormatException("truncated overflow chain")
        return out
    }

    private fun record(r: ByteArray, wanted: Set<Int>?): List<Any?> {
        val (hdrLen, n0) = varint(r, 0)
        var ho = n0
        val types = ArrayList<Long>()
        while (ho < hdrLen) { val (t, n) = varint(r, ho); types += t; ho += n }
        var bo = hdrLen.toInt()
        val out = ArrayList<Any?>(types.size)
        types.forEachIndexed { i, t ->
            val len = serialLen(t)
            out += if (wanted == null || i in wanted) value(r, bo, t, len) else null
            bo += len
        }
        return out
    }

    private fun serialLen(t: Long): Int = when {
        t == 0L || t == 8L || t == 9L -> 0
        t in 1..4 -> t.toInt()
        t == 5L -> 6; t == 6L || t == 7L -> 8
        t >= 12 && t % 2 == 0L -> ((t - 12) / 2).toInt()
        t >= 13 -> ((t - 13) / 2).toInt()
        else -> throw SqliteFormatException("bad serial type $t")
    }

    private fun value(r: ByteArray, o: Int, t: Long, len: Int): Any? = when {
        t == 0L -> null
        t == 8L -> 0L; t == 9L -> 1L
        t in 1..6 -> { var v = 0L; for (i in 0 until len) v = (v shl 8) or (r[o + i].toLong() and 0xFF)
            val bits = len * 8; if (bits < 64 && ((v shr (bits - 1)) and 1L) == 1L) v or (-1L shl bits) else v }
        t == 7L -> ByteBuffer.wrap(r, o, 8).order(ByteOrder.BIG_ENDIAN).double
        t >= 12 && t % 2 == 0L -> r.copyOfRange(o, o + len)
        else -> String(r, o, len, when (encoding) { 2 -> Charsets.UTF_16LE; 3 -> Charsets.UTF_16BE; else -> Charsets.UTF_8 })
    }

    companion object {
        /** Opens [file] (and `<file>-wal` if present) read-only. */
        fun open(file: File): SqliteReader {
            val raf = RandomAccessFile(file, "r")
            try {
                val hdr = ByteArray(100)
                raf.readFully(hdr)
                if (String(hdr, 0, 15, Charsets.US_ASCII) != "SQLite format 3") throw SqliteFormatException("not an SQLite 3 database")
                var ps = u16(hdr, 16); if (ps == 1) ps = 65536
                val reserved = hdr[20].toInt() and 0xFF
                val enc = u32(hdr, 56).let { if (it == 0) 1 else it }
                val wal = File(file.path + "-wal")
                val pages = if (wal.isFile && wal.length() >= 32) readWal(wal, ps) else emptyMap()
                return SqliteReader(raf, pages, ps, reserved, enc)
            } catch (e: Throwable) { raf.close(); throw e }
        }

        /** Committed pages of a WAL, newest copy of each, verified by salts and the cumulative checksum. */
        internal fun readWal(wal: File, dbPageSize: Int): Map<Int, ByteArray> {
            val bytes = wal.readBytes()
            val bb = ByteBuffer.wrap(bytes).order(ByteOrder.BIG_ENDIAN)
            val magic = bb.getInt(0)
            if (magic != 0x377f0682 && magic != 0x377f0683) return emptyMap()
            val bigEndianSum = (magic and 1) == 1
            val ps = bb.getInt(8)
            if (ps != dbPageSize && !(ps == 65536 && dbPageSize == 65536)) return emptyMap()
            val salt1 = bb.getInt(16); val salt2 = bb.getInt(20)
            var (s0, s1) = checksum(bytes, 0, 24, 0, 0, bigEndianSum)
            if (s0 != bb.getInt(24) || s1 != bb.getInt(28)) return emptyMap()
            val committed = HashMap<Int, ByteArray>()
            val pending = HashMap<Int, ByteArray>()
            var off = 32
            while (off + 24 + ps <= bytes.size) {
                val pageNo = bb.getInt(off); val commitSize = bb.getInt(off + 4)
                if (bb.getInt(off + 8) != salt1 || bb.getInt(off + 12) != salt2) break
                val a = checksum(bytes, off, 8, s0, s1, bigEndianSum)
                val b = checksum(bytes, off + 24, ps, a.first, a.second, bigEndianSum)
                if (b.first != bb.getInt(off + 16) || b.second != bb.getInt(off + 20)) break
                s0 = b.first; s1 = b.second
                pending[pageNo] = bytes.copyOfRange(off + 24, off + 24 + ps)
                if (commitSize != 0) { committed.putAll(pending); pending.clear() }
                off += 24 + ps
            }
            return committed
        }

        private fun checksum(b: ByteArray, off: Int, len: Int, i0: Int, i1: Int, big: Boolean): Pair<Int, Int> {
            val bb = ByteBuffer.wrap(b, off, len).order(if (big) ByteOrder.BIG_ENDIAN else ByteOrder.LITTLE_ENDIAN)
            var s0 = i0; var s1 = i1
            var i = 0
            while (i < len) {
                s0 += bb.getInt(off + i) + s1
                s1 += bb.getInt(off + i + 4) + s0
                i += 8
            }
            return s0 to s1
        }

        internal fun u16(b: ByteArray, o: Int) = ((b[o].toInt() and 0xFF) shl 8) or (b[o + 1].toInt() and 0xFF)
        internal fun u32(b: ByteArray, o: Int) = ((b[o].toInt() and 0xFF) shl 24) or ((b[o + 1].toInt() and 0xFF) shl 16) or
            ((b[o + 2].toInt() and 0xFF) shl 8) or (b[o + 3].toInt() and 0xFF)

        /** SQLite varint: value and byte count. */
        internal fun varint(b: ByteArray, o: Int): Pair<Long, Int> {
            var v = 0L
            for (i in 0 until 8) {
                val x = b[o + i].toInt() and 0xFF
                v = (v shl 7) or (x and 0x7F).toLong()
                if (x and 0x80 == 0) return v to (i + 1)
            }
            v = (v shl 8) or (b[o + 8].toLong() and 0xFF)
            return v to 9
        }

        /** Column names (and declarations) from a CREATE TABLE statement; table constraints are skipped. */
        internal fun parseColumns(sql: String): List<Pair<String, String>> {
            val open = sql.indexOf('('); val close = sql.lastIndexOf(')')
            if (open < 0 || close <= open) return emptyList()
            val body = sql.substring(open + 1, close)
            val parts = ArrayList<String>(); var depth = 0; val cur = StringBuilder(); var quote: Char? = null
            for (c in body) {
                when {
                    quote != null -> { cur.append(c); if (c == quote) quote = null }
                    c == '"' || c == '\'' || c == '`' || c == '[' -> { cur.append(c); quote = if (c == '[') ']' else c }
                    c == '(' -> { depth++; cur.append(c) }
                    c == ')' -> { depth--; cur.append(c) }
                    c == ',' && depth == 0 -> { parts += cur.toString(); cur.clear() }
                    else -> cur.append(c)
                }
            }
            if (cur.isNotBlank()) parts += cur.toString()
            val constraint = Regex("^(CONSTRAINT|PRIMARY|UNIQUE|CHECK|FOREIGN)\\b", RegexOption.IGNORE_CASE)
            return parts.map { it.trim() }.filter { it.isNotEmpty() && !constraint.containsMatchIn(it) }.map { def ->
                val name = Regex("^(\"[^\"]+\"|`[^`]+`|\\[[^]]+]|\\S+)").find(def)!!.value.trim('"', '`', '[', ']')
                name to def.substring(def.indexOf(' ').let { if (it < 0) def.length else it }).trim()
            }
        }
    }
}

class SqliteFormatException(msg: String) : Exception(msg)
