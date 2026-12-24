"""Start isolated, disposable databases for OCE. Requires Docker Desktop and Python 3."""
import json
import os
import re
import secrets
import subprocess
import sys
import time

# The names and loopback ports are reserved for this fixture. Never seed by name.
SERVICES = {
    "pg": ("postgres:16-alpine", 15432, 5432, "POSTGRES_PASSWORD"),
    "ch": ("clickhouse/clickhouse-server:24-alpine", 18123, 8123, "CLICKHOUSE_PASSWORD"),
    "mongo": ("mongo:7", 37017, 27017, "MONGO_INITDB_ROOT_PASSWORD"),
    "td": ("tdengine/tsdb:3.4.2.2", 16041, 6041, None),
}
N = 600
DEVICE = "D10086"


def docker(*args, env=None, timeout=90):
    result = subprocess.run(["docker", *args], capture_output=True, text=True,
                            env=env, timeout=timeout)
    if result.returncode:
        raise RuntimeError(result.stderr.strip() or result.stdout.strip() or "Docker command failed")
    return result.stdout.strip()


def fixture():
    start = int(time.time() // 60 - 50) * 60000
    return [
        dict(event_id=i+1, device_id=f"D{10086+i%12}", event_ms=start+i*5000,
             power=round(20 + (i*17 % 900)/10, 1), status_code=int(i % 17 == 0))
        for i in range(N)
    ]


def seed(key, rows):
    if key == "mongo":
        docs = [dict(r, site={"zone": f"Z{i%3}", "tags": ["demo", "meter"]},
                     note=None if i % 5 else '测试, "设备"') for i, r in enumerate(rows)]
        return ["db.events.insertMany(" + json.dumps(docs, ensure_ascii=False, separators=(',', ':')) + ");"]
    schema = {
        "pg": "event_id INTEGER PRIMARY KEY, device_id TEXT, event_ms BIGINT, power DOUBLE PRECISION, status_code INTEGER",
        "ch": "event_id UInt32, device_id String, event_ms Int64, power Float64, status_code UInt8",
        "td": "ts TIMESTAMP, event_id INT, device_id VARCHAR(16), event_ms BIGINT, power DOUBLE, status_code INT",
    }[key]
    engine = " ENGINE = MergeTree ORDER BY event_id" if key == "ch" else ""
    statements = ["CREATE DATABASE oce_demo;"] if key == "td" else []
    statements.append(f"CREATE TABLE oce_demo.events ({schema}){engine};" if key == "td"
                      else f"CREATE TABLE events ({schema}){engine};")
    for offset in range(0, N, 100):
        values = []
        for row in rows[offset:offset+100]:
            ts = str(row["event_ms"]) + "," if key == "td" else ""
            values.append(("(" + ts + "{event_id},'{device_id}',{event_ms},{power},{status_code})").format(**row))
        table = "oce_demo.events" if key == "td" else "events"
        statements.append(f"INSERT INTO {table} VALUES " + (" " if key == "td" else ",").join(values) + ";")
    return statements


def execute(key, cid, statement):
    # Use clients inside the exact containers just created, never host database ports.
    if key == "pg":
        cmd = ["psql", "-XAt", "-v", "ON_ERROR_STOP=1", "-U", "postgres", "-d", "oce_demo", "-c", statement]
    elif key == "ch":
        cmd = ["sh", "-c", 'exec clickhouse-client --user default --password "$CLICKHOUSE_PASSWORD" --database oce_demo --query "$1"', "sh", statement]
    elif key == "mongo":
        cmd = ["sh", "-c", 'exec mongosh --quiet --username demo --password "$MONGO_INITDB_ROOT_PASSWORD" --authenticationDatabase admin oce_demo --eval "$1"', "sh", statement]
    else:
        cmd = ["taos", "-s", statement]
    out = docker("exec", cid, *cmd, timeout=25)
    if key == "td" and re.search(r"DB error|ERROR|failed", out, re.I):
        raise RuntimeError(out[-400:])
    return out


def wait_ready(key, cid):
    deadline = time.monotonic()+100
    while True:
        try:
            if key in ("pg", "mongo"):
                # Initialization uses a temporary server before the entrypoint execs PID 1.
                expected = "postgres" if key == "pg" else "mongod"
                if docker("exec", cid, "cat", "/proc/1/comm") != expected:
                    raise RuntimeError("initialization not complete")
            out = execute(key, cid, "db.runCommand({ping:1}).ok" if key == "mongo"
                          else "SELECT server_version();" if key == "td" else "SELECT 1;")
            if key == "td" and "3.4.2.2" not in out:
                raise RuntimeError("TDengine not ready")
            if key != "td" and out.splitlines()[-1:] != ["1"]:
                raise RuntimeError("database not ready")
            return
        except RuntimeError:
            if time.monotonic() >= deadline:
                raise
            time.sleep(2)


def verify(key, cid):
    for device, expected in [(None, N), (DEVICE, N//12)]:
        if key == "mongo":
            query = "db.events.countDocuments(" + json.dumps({"device_id": device} if device else {}) + ")"
        else:
            table = "oce_demo.events" if key == "td" else "events"
            query = "SELECT COUNT(*) FROM " + table + (f" WHERE device_id='{device}'" if device else "") + ";"
        out = execute(key, cid, query)
        if not re.search(rf"(?m)^\s*\|?\s*{expected}\s*\|?\s*$", out):
            raise RuntimeError(f"{key}: unexpected count, expected {expected}, got {out[-240:]}")


def main():
    rows = fixture()
    scripts = {key: seed(key, rows) for key in SERVICES}
    if sys.argv[1:] == ["--check"]:
        assert len({r["event_ms"] for r in rows}) == N
        assert len({r["device_id"] for r in rows}) == 12
        for script in scripts.values():
            assert "".join(script).count(DEVICE) == N//12
        print("Fixture validated offline (no database queries).")
        return
    if sys.argv[1:]:
        raise SystemExit("Usage: python3 tests/demo.py [--check]")
    existing = docker("ps", "-a", "--format", "{{.Names}}").splitlines()
    if any("oce-demo-"+key in existing for key in SERVICES):
        raise RuntimeError("OCE demo containers already exist. No changes made.")
    token = secrets.token_hex(16)
    created = {}
    try:
        for key, (image, port, internal, var) in SERVICES.items():
            env = os.environ.copy()
            options = []
            if var:
                env[var] = token
                options += ["-e", var]
            options += {"pg": ["-e", "POSTGRES_DB=oce_demo"],
                        "mongo": ["-e", "MONGO_INITDB_ROOT_USERNAME=demo"],
                        "ch": ["-e", "CLICKHOUSE_DB=oce_demo"], "td": []}[key]
            created[key] = docker("run", "--rm", "-d", "--name", "oce-demo-"+key,
                                  "-p", f"127.0.0.1:{port}:{internal}", *options, image,
                                  env=env, timeout=600)
        for key, cid in created.items():
            wait_ready(key, cid)
            for statement in scripts[key]:
                execute(key, cid, statement)
            verify(key, cid)
            print(f"{key} 127.0.0.1:{SERVICES[key][1]} oce_demo.events verified {N} rows, {DEVICE}: {N//12}")
    except BaseException:
        for cid in created.values():
            try:
                docker("stop", "-t", "3", cid)
            except RuntimeError as err:
                print(err, file=sys.stderr)
        raise
    print("Copy PG / ClickHouse / MongoDB demo password on macOS:")
    print("docker exec oce-demo-pg sh -c 'printf %s \"$POSTGRES_PASSWORD\"' | pbcopy")
    print("TDengine uses the image's default root login. Stopping removes these disposable containers.")


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, subprocess.TimeoutExpired) as error:
        sys.exit(str(error))
