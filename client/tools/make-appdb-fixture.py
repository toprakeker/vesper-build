#!/usr/bin/env python3
"""Synthetic Modrinth App app.db fixtures for Vesper's account tests. FAKE tokens only (unsigned JWT shapes).

usage: make-appdb-fixture.py <out-dir>
writes:
  modrinth-app.sqlite              the Modrinth schema (migrations/20240711194701_init.sql shape), 3 accounts:
                                   VesperFresh (valid ~10 years), VesperExpired (expired), VesperLongToken (6 KB token
                                   -> overflow pages)
  many-users.sqlite                600 accounts (interior b-tree pages), 1 KB page size
  wal.sqlite + wal.sqlite-wal      WAL mode, the last account and an expiry update only in the WAL (uncheckpointed)
"""
import base64, json, os, shutil, sqlite3, sys, time, uuid

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
SCHEMA = """
CREATE TABLE minecraft_users (
    uuid TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT FALSE,
    username TEXT NOT NULL,
    access_token TEXT NOT NULL,
    refresh_token TEXT NOT NULL,
    expires INTEGER NOT NULL,
    PRIMARY KEY (uuid)
);
CREATE TABLE modrinth_users (id TEXT NOT NULL, active INTEGER NOT NULL DEFAULT FALSE, session_id TEXT NOT NULL, expires INTEGER NOT NULL, PRIMARY KEY (id));
CREATE TABLE settings (id INTEGER NOT NULL CHECK (id = 0), max_concurrent_downloads INTEGER NOT NULL DEFAULT 10, theme TEXT NOT NULL DEFAULT 'dark', PRIMARY KEY (id));
"""
NOW = 1_800_000_000  # fixed "now" is not used by the reader; expiries are relative to real time below
now = int(time.time())


def b64(d):
    return base64.urlsafe_b64encode(json.dumps(d).encode()).rstrip(b"=").decode()


def fake_jwt(exp, pad=0):
    body = {"xuid": "2535400000000000", "exp": exp, "iat": exp - 86400, "fake": "x" * pad}
    return b64({"alg": "none", "typ": "JWT"}) + "." + b64(body) + ".FAKE-SIGNATURE-NOT-A-REAL-TOKEN"


def users(n_extra=0):
    rows = [
        (str(uuid.UUID("11111111-2222-3333-4444-555555555555")), 1, "VesperFresh", fake_jwt(now + 3650 * 86400), "FAKE-REFRESH-1", now + 3650 * 86400),
        (str(uuid.UUID("66666666-7777-8888-9999-aaaaaaaaaaaa")), 0, "VesperExpired", fake_jwt(now - 3600), "FAKE-REFRESH-2", now - 3600),
        (str(uuid.UUID("bbbbbbbb-cccc-dddd-eeee-ffffffffffff")), 0, "VesperLongToken", fake_jwt(now + 3650 * 86400, pad=6000), "FAKE-REFRESH-3", now + 3650 * 86400),
    ]
    for i in range(n_extra):
        u = uuid.UUID(int=i + 1)
        rows.append((str(u), 0, f"User{i:04d}", fake_jwt(now + 3650 * 86400 + i), "FAKE-REFRESH", now + 3650 * 86400 + i))
    return rows


def make(path, rows, page_size=4096):
    for ext in ("", "-wal", "-shm"):
        if os.path.exists(path + ext):
            os.remove(path + ext)
    c = sqlite3.connect(path)
    c.execute(f"PRAGMA page_size={page_size}")
    c.executescript(SCHEMA)
    c.executemany("INSERT INTO minecraft_users VALUES (?,?,?,?,?,?)", rows)
    c.execute("INSERT INTO settings (id) VALUES (0)")
    c.commit()
    c.close()


make(os.path.join(out, "modrinth-app.sqlite"), users())
make(os.path.join(out, "many-users.sqlite"), users(600), page_size=1024)

# WAL: the base db holds two accounts; a third account and a changed expiry exist only in the WAL
wal = os.path.join(out, "wal.sqlite")
for ext in ("", "-wal", "-shm"):
    if os.path.exists(wal + ext):
        os.remove(wal + ext)
c = sqlite3.connect(wal)
c.execute("PRAGMA journal_mode=WAL")
c.execute("PRAGMA wal_autocheckpoint=0")
c.executescript(SCHEMA)
c.executemany("INSERT INTO minecraft_users VALUES (?,?,?,?,?,?)", users()[:2])
c.commit()
c.execute("PRAGMA wal_checkpoint(TRUNCATE)")
c.execute("INSERT INTO minecraft_users VALUES (?,?,?,?,?,?)",
          (str(uuid.UUID("12345678-1234-1234-1234-123456789abc")), 0, "OnlyInWal", fake_jwt(now + 3650 * 86400), "FAKE", now + 3650 * 86400))
c.execute("UPDATE minecraft_users SET expires = ? WHERE username = 'VesperExpired'", (now - 7200,))
c.commit()
# an uncommitted transaction must be ignored by readers
c.execute("BEGIN")
c.execute("INSERT INTO minecraft_users VALUES ('99999999-9999-9999-9999-999999999999', 0, 'Uncommitted', 'x', 'x', 1)")
snap = os.path.join(out, "wal-snapshot")
os.makedirs(snap, exist_ok=True)
shutil.copy(wal, os.path.join(out, "wal-copy.sqlite"))
shutil.copy(wal + "-wal", os.path.join(out, "wal-copy.sqlite-wal"))
c.rollback()
c.close()
for ext in ("", "-wal", "-shm"):
    if os.path.exists(wal + ext):
        os.remove(wal + ext)
os.rename(os.path.join(out, "wal-copy.sqlite"), wal)
os.rename(os.path.join(out, "wal-copy.sqlite-wal"), wal + "-wal")
os.rmdir(snap)
print("fixtures in", out, sorted(os.listdir(out)))
