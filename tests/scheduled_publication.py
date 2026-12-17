"""Exercise C14 across Go and Rust binaries against disposable SQLite databases."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import re
import secrets
import sqlite3
import subprocess
import tempfile
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen


@contextmanager
def server(binary, db, password):
    for role in ("publisher", "administrator", "editor"):
        subprocess.run([binary, "-db", str(db), "user", "create", "-username", role, "-role", role],
                       input=password + "\n", text=True, check=True, timeout=30)
    with db.with_suffix(".log").open("w+") as log:
        process = subprocess.Popen([binary, "-db", str(db), "serve", "-addr", "127.0.0.1:0"],
                                   stdout=log, stderr=log)
        try:
            for _ in range(300):
                log.seek(0)
                match = re.search(r"http://127\.0\.0\.1:(\d+)", log.read())
                if match:
                    yield match[0]
                    return
                if process.poll() is not None:
                    break
                time.sleep(0.05)
            raise RuntimeError("server did not start")
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def expect(url, route, status, method="GET", data=None, cookie=""):
    headers = {"Origin": url, "Cookie": cookie}
    payload = None
    if data is not None:
        headers["Content-Type"] = "application/json"
        payload = json.dumps(data).encode()
    request = Request(url + route, data=payload, headers=headers, method=method)
    try:
        response = urlopen(request, timeout=15)
    except HTTPError as error:
        response = error
    with response:
        body = response.read()
        assert response.code == status, (route, response.code, body, status)
        if status == 200 and route != "/api/v1/auth/login" and response.headers.get("Content-Type", "").startswith("application/json"):
            return json.loads(body)
        return response.headers, body


def worker(binary, db, success=True):
    result = subprocess.run([binary, "-db", str(db), "worker", "--once"],
                            capture_output=True, text=True, timeout=30)
    assert (result.returncode == 0) == success, result.stderr


def fixture(db, sql, params=()):
    with closing(sqlite3.connect(db, timeout=10)) as connection, connection:
        return connection.execute(sql, params).fetchall()


def exercise(producer, consumer, db):
    password = secrets.token_hex(16)
    # Reconstruct the v5 starting point from the v6 schema by removing the C14-only table.
    seed = db.with_suffix(".txt")
    seed.write_text("Existing article")
    subprocess.run([producer, "-db", str(db), "draft", "-slug", "existing", "-title", "Existing",
                    "-file", str(seed)], check=True, capture_output=True, timeout=30)
    fixture(db, "DROP TABLE publication_jobs")
    fixture(db, "PRAGMA user_version=5")
    with server(producer, db, password) as url:
        def sign_in(role):
            headers, _ = expect(url, "/api/v1/auth/login", 200, "POST",
                                {"username": role, "password": password})
            return headers["Set-Cookie"].split(";", 1)[0]

        def api(slug, suffix, status=200, method="GET", data=None, cookie=None):
            return expect(url, f"/api/v1/articles/{slug}{suffix}", status, method, data,
                          admin if cookie is None else cookie)

        def create(slug):
            expect(url, "/api/v1/articles", 201, "POST",
                   {"slug": slug, "title": slug, "body": "Scheduled body"}, admin)
            history = api(slug, "")
            return dict(revision=history["draft_revision_id"], version=history["lock_version"])

        def enqueue(slug, target, cookie=None, offset=timezone.utc):
            due = datetime.now(offset) + timedelta(minutes=10)
            job = api(slug, "/schedule", method="PUT",
                      data=dict(target, run_at=due.isoformat(timespec="seconds")), cookie=cookie)
            assert job["due_at"] == int(due.timestamp())
            return job

        def make_due(job):
            fixture(db, "UPDATE publication_jobs SET available_at=0,due_at=0 WHERE id=?", (job["id"],))

        admin, editor, publisher = (sign_in(role) for role in ("administrator", "editor", "publisher"))
        assert api("existing", "")["draft_revision_id"] > 0
        target = create("first")
        api("first", "/schedule", 403, "PUT",
            dict(target, run_at="2099-01-01T00:00:00Z"), editor)
        api("first", "/schedule", 400, "PUT", dict(target, run_at="2099-01-01T00:00:00"), admin)
        api("first", "/schedule", 400, "PUT", dict(target, run_at="2000-01-01T00:00:00Z"), admin)
        first = enqueue("first", target)
        replacement = enqueue("first", target, offset=timezone(timedelta(hours=7)))
        assert first["id"] != replacement["id"]
        api("first", f"/schedule/{first['id']}", 409, "DELETE")
        worker(consumer, db)
        expect(url, "/articles/first", 404)
        assert api("first", "/schedule")["attempts"] == 0
        make_due(replacement)
        # Model a worker that exited after acquiring a lease. A fresh process must recover it.
        fixture(db, """UPDATE publication_jobs SET status='running',attempts=1,
                       lease_token='expired',lease_until=0 WHERE id=?""", (replacement["id"],))
        with ThreadPoolExecutor(max_workers=2) as pool:
            list(pool.map(lambda binary: worker(binary, db), (producer, consumer)))
        worker(consumer, db)
        expect(url, "/articles/first", 200)
        assert api("first", "/schedule")["status"] == "published"
        assert fixture(db, """SELECT u.username FROM publication_events e JOIN users u ON u.id=e.actor_id
                              JOIN articles a ON a.id=e.article_id WHERE a.slug='first'""") == [("administrator",)]

        for slug, action, expected in (
            ("cancel", "cancel", "canceled"), ("stale", "edit", "conflict"),
            ("revoked", "revoke", "forbidden"), ("manual", "publish", "canceled"),
            ("withdraw", "unpublish", "canceled"), ("rollback", "fail", "failed"),
            ("unknown", "unknown_kind", "failed"), ("exhausted", "expired_attempts", "failed"),
        ):
            target = create(slug)
            if action == "unpublish":
                api(slug, "/publish", 204, "POST", target)
                api(slug, "/draft", 204, "PUT", {"title": slug, "body": "New draft", "version": target["version"]})
                history = api(slug, "")
                target = dict(revision=history["draft_revision_id"], version=history["lock_version"])
            job = enqueue(slug, target, publisher if action == "revoke" else None)
            if action == "cancel":
                api(slug, f"/schedule/{job['id']}", 403, "DELETE", cookie=editor)
                api(slug, f"/schedule/{job['id']}", 204, "DELETE")
            elif action == "edit":
                api(slug, "/draft", 204, "PUT", {"title": slug, "body": "Changed", "version": target["version"]})
            elif action == "revoke":
                subprocess.run([producer, "-db", str(db), "user", "disable", "-username", "publisher"],
                               check=True, timeout=30)
            elif action == "publish":
                api(slug, "/publish", 204, "POST", target)
            elif action == "unpublish":
                api(slug, "/unpublish", 204, "POST", dict(target, revision=history["published_revision_id"]))
            elif action == "fail":
                fixture(db, """CREATE TRIGGER reject_completion BEFORE UPDATE ON publication_jobs
                    WHEN NEW.status='published' BEGIN SELECT RAISE(ABORT,'test rollback'); END""")
            elif action == "unknown_kind":
                fixture(db, "UPDATE publication_jobs SET payload_version=2 WHERE id=?", (job["id"],))
            elif action == "expired_attempts":
                fixture(db, """UPDATE publication_jobs SET status='running',attempts=5,
                               lease_token='expired',lease_until=0 WHERE id=?""", (job["id"],))
            make_due(job)
            worker(consumer, db, success=(action != "fail"))
            if action == "fail":
                fixture(db, "DROP TRIGGER reject_completion")
                assert fixture(db, """SELECT COUNT(*) FROM publication_events e JOIN articles a
                                       ON e.article_id=a.id WHERE a.slug='rollback'""") == [(0,)]
            assert api(slug, "/schedule")["status"] == expected, slug
            expect(url, f"/articles/{slug}", 200 if action == "publish" else 404)

        target = create("clock")
        due = datetime.now(timezone.utc) + timedelta(seconds=4)
        api("clock", "/schedule", method="PUT", data=dict(target, run_at=due.isoformat()))
        expect(url, "/articles/clock", 404)
        process = subprocess.Popen([consumer, "-db", str(db), "worker"])
        try:
            deadline = time.monotonic() + 20
            while api("clock", "/schedule")["status"] != "published":
                assert time.monotonic() < deadline and process.poll() is None
                time.sleep(0.25)
            expect(url, "/articles/clock", 200)
        finally:
            process.terminate()
            process.wait(10)

        status = subprocess.check_output([consumer, "-db", str(db), "worker", "--status"], text=True)
        assert json.loads(status) == dict(pending=0, running=0, failed=3, retries=0, oldest_due_at=None)
        assert fixture(db, "PRAGMA user_version") == [(6,)]
        assert not fixture(db, "PRAGMA foreign_key_check")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--producer", required=True, type=lambda p: str(Path(p).resolve()))
    parser.add_argument("--consumer", required=True, type=lambda p: str(Path(p).resolve()))
    parser.add_argument("--work-dir", required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=args.work_dir) as directory:
        exercise(args.producer, args.consumer, Path(directory) / "cms.db")
    print("Scheduled publication and worker acceptance passed")


if __name__ == "__main__":
    main()
