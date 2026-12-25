"""Run the milestone-zero contract against Go and Rust executables."""

import argparse
import contextlib
import http.client
import re
import shutil
import sqlite3
import subprocess
import tempfile
import time
from html.parser import HTMLParser
from pathlib import Path


PUBLIC = "bai-dang"
DRAFT = "bai-nhap"
TITLE = "Bài tiếng Việt"
PRIVATE_TITLE = "Bản nháp riêng"
BODY = "Dòng đầu & <ghi chú>.\nDòng tiếp theo.\n"
FIXED_TIME = 1_700_000_000
TIMEOUT = 15


class CheckFailed(Exception):
    pass


def check(condition, message):
    if not condition:
        raise CheckFailed(message)


def cli(binary, database, *args, succeeds=True):
    result = subprocess.run(
        [str(binary), "-db", str(database), *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=TIMEOUT,
    )
    check(
        (result.returncode == 0) == succeeds,
        f"{args[0]} exited {result.returncode}: {result.stderr.strip()}",
    )
    return result.stdout


def save_draft(binary, database, slug, title, article):
    output = cli(binary, database, "draft", "-slug", slug, "-title", title, "-file", str(article))
    check(slug in output, f"draft acknowledgement omitted {slug}")


def publish(binary, database, slug):
    output = cli(binary, database, "publish", "-slug", slug)
    check(f"/articles/{slug}" in output, f"publish acknowledgement omitted {slug}")


@contextlib.contextmanager
def server(binary, database, log_path, *serve_flags):
    with log_path.open("wb") as log:
        process = subprocess.Popen(
            [str(binary), "-db", str(database), "serve", "-addr", "127.0.0.1:0", *serve_flags],
            stdout=log,
            stderr=subprocess.STDOUT,
        )
        try:
            deadline = time.monotonic() + TIMEOUT
            while time.monotonic() < deadline:
                output = log_path.read_text(encoding="utf-8")
                address = re.search(r"http://127\.0\.0\.1:(\d+)", output)
                if address:
                    yield int(address.group(1))
                    return
                check(process.poll() is None, f"server exited before listening: {output}")
                time.sleep(0.05)
            raise CheckFailed("server did not report its loopback port")
        finally:
            if process.poll() is None:
                process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)


def request(port, path, status, cache, method="GET"):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=TIMEOUT)
    try:
        connection.request(method, path)
        response = connection.getresponse()
        body = response.read().decode("utf-8")
        check(response.status == status, f"{method} {path} returned {response.status}, expected {status}")
        check(response.getheader("Cache-Control") == cache, f"{method} {path} cache policy differs")
        if status in (200, 404):
            check(response.getheader("Content-Type") == "text/html; charset=utf-8", f"{method} {path} content type differs")
            check(response.getheader("X-Content-Type-Options") == "nosniff", f"{method} {path} lacks nosniff")
        return body
    finally:
        connection.close()


class ArticleBody(HTMLParser):
    """Read the rendered plain text without comparing template whitespace."""

    def __init__(self):
        super().__init__()
        self.in_body = False
        self.parts = []

    def handle_starttag(self, tag, attrs):
        if tag == "p" and "body" in (dict(attrs).get("class") or "").split():
            self.in_body = True

    def handle_endtag(self, tag):
        if tag == "p":
            self.in_body = False

    def handle_data(self, data):
        if self.in_body:
            self.parts.append(data)


def check_detail(port, slug, title):
    page = request(port, f"/articles/{slug}", 200, "no-cache")
    check(f"<h1>{title}</h1>" in page, "published article title differs")
    article = ArticleBody()
    article.feed(page)
    article.close()
    check("".join(article.parts) == BODY, "published text differs or was not escaped")
    request(port, f"/articles/{slug}", 200, "no-cache", method="HEAD")
    return page


def check_private(port, slug, title):
    index = request(port, "/", 200, "no-cache")
    check(title not in index and f"/articles/{slug}" not in index, "draft appeared in the public list")
    detail = request(port, f"/articles/{slug}", 404, "no-store")
    check(title not in detail, "draft text appeared in the public 404")
    check(detail == request(port, "/articles/never-created", 404, "no-store"),
          "missing and unpublished articles must return the same HTML")
    check('<main>' in detail and '<a href="/">' in detail, "404 page needs a landmark and index link")
    check(not request(port, f"/articles/{slug}", 404, "no-store", method="HEAD"),
          "HEAD on an unpublished article returned a body")


def record(database, slug):
    with contextlib.closing(sqlite3.connect(database)) as connection:
        version = connection.execute("PRAGMA user_version").fetchone()[0]
        if version == 1:
            query = "SELECT id, title, body, published_at FROM articles WHERE slug = ?"
        else:
            check(version in (2, 3, 4, 5, 6), f"unsupported acceptance fixture schema v{version}")
            query = (
                "SELECT a.id, r.title, r.body, a.published_at FROM articles a "
                "JOIN article_revisions r ON r.id = a.draft_revision_id WHERE a.slug = ?"
            )
        return connection.execute(query, (slug,)).fetchone()


def check_database(database):
    with contextlib.closing(sqlite3.connect(database)) as connection:
        version = connection.execute("PRAGMA user_version").fetchone()[0]
        check(version in (1, 2, 3, 4, 5, 6), f"unsupported acceptance fixture schema v{version}")
        check(connection.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "SQLite integrity check failed")
        return version


def lifecycle(binary, directory):
    database = directory / "articles #1.db"
    article = directory / "article.txt"
    article.write_text(BODY, encoding="utf-8")
    with server(binary, database, directory / "server.log") as port:
        request(port, "/", 200, "no-cache", method="HEAD")
        save_draft(binary, database, PUBLIC, TITLE, article)
        before = record(database, PUBLIC)
        check(before is not None and before[1:] == (TITLE, BODY, None), "draft row does not match the input")
        cli(binary, database, "draft", "-slug", PUBLIC, "-title", "Duplicate", "-file", str(article), succeeds=False)
        check(record(database, PUBLIC) == before, "duplicate create changed the original draft")
        cli(binary, database, "draft", "-slug", "a--b", "-title", TITLE, "-file", str(article), succeeds=False)
        cli(binary, database, "draft", "-slug", "no-file", "-title", TITLE, succeeds=False)
        cli(binary, database, "publish", "-slug", "missing", succeeds=False)
        check(record(database, "a--b") is None and record(database, "no-file") is None, "invalid input stored a row")
        check_private(port, PUBLIC, TITLE)

        publish(binary, database, PUBLIC)
        published = record(database, PUBLIC)
        check(published[:3] == before[:3] and published[3] > 0, "publish changed the article or omitted its timestamp")
        index = request(port, "/", 200, "no-cache")
        check(TITLE in index and f'href="/articles/{PUBLIC}"' in index, "published article missing from the index")
        check_detail(port, PUBLIC, TITLE)
        with contextlib.closing(sqlite3.connect(database)) as connection, connection:
            connection.execute("UPDATE articles SET published_at = ? WHERE slug = ?", (FIXED_TIME, PUBLIC))
        publish(binary, database, PUBLIC)
        check(record(database, PUBLIC) == (*published[:3], FIXED_TIME), "publishing again changed the record")

    with server(binary, database, directory / "restarted.log") as port:
        page = check_detail(port, PUBLIC, TITLE)
        check('datetime="2023-11-14"' in page, "publication date differs after restart")
    return check_database(database)


def handoff(creator, receiver, directory):
    original = directory / "original.db"
    copied = directory / "handoff.db"
    article = directory / "article.txt"
    article.write_text(BODY, encoding="utf-8")
    save_draft(creator, original, PUBLIC, TITLE, article)
    save_draft(creator, original, DRAFT, PRIVATE_TITLE, article)
    publish(creator, original, PUBLIC)
    original_public = record(original, PUBLIC)
    original_draft = record(original, DRAFT)
    shutil.copyfile(original, copied)

    with server(receiver, copied, directory / "receiver.log") as port:
        check_detail(port, PUBLIC, TITLE)
        check_private(port, DRAFT, PRIVATE_TITLE)
        publish(receiver, copied, DRAFT)
        check_detail(port, DRAFT, PRIVATE_TITLE)
        index = request(port, "/", 200, "no-cache")
        check(f"/articles/{DRAFT}" in index, "receiver index omitted the newly published article")

    with server(creator, copied, directory / "creator.log") as port:
        check_detail(port, DRAFT, PRIVATE_TITLE)
        check_detail(port, PUBLIC, TITLE)
    check(record(copied, PUBLIC) == original_public, "handoff changed the original published record")
    check(record(original, DRAFT) == original_draft, "the receiver changed the source database")
    return check_database(copied)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--go", type=Path, help="path to the Go binary")
    parser.add_argument("--rust", type=Path, help="path to the Rust binary")
    parser.add_argument("--work-dir", type=Path, help="parent directory for disposable SQLite databases and logs")
    args = parser.parse_args()
    binaries = {name: path.resolve() for name, path in (("go", args.go), ("rust", args.rust)) if path}
    if not binaries:
        parser.error("supply --go, --rust, or both")
    for name, binary in binaries.items():
        if not binary.is_file():
            parser.error(f"{name} binary does not exist: {binary}")
    if args.work_dir is not None and not args.work_dir.is_dir():
        parser.error("--work-dir must be an existing directory")

    try:
        versions = set()
        with tempfile.TemporaryDirectory(prefix="cms-acceptance-", dir=args.work_dir) as tmp:
            root = Path(tmp)
            for name, binary in binaries.items():
                directory = root / name
                directory.mkdir()
                print(f"RUN {name}: CLI and HTTP publishing lifecycle", flush=True)
                versions.add(lifecycle(binary, directory))
                print(f"PASS {name}: CLI and HTTP publishing lifecycle", flush=True)
            if len(binaries) == 2:
                check(len(versions) == 1, "paired handoff requires binaries on the same SQLite schema version")
                version = versions.pop()
                for creator, receiver in (("go", "rust"), ("rust", "go")):
                    directory = root / f"{creator}-to-{receiver}"
                    directory.mkdir()
                    print(f"RUN {creator} -> {receiver} -> {creator}: SQLite v{version} handoff", flush=True)
                    check(handoff(binaries[creator], binaries[receiver], directory) == version,
                          "database schema version changed during the handoff")
                    print(f"PASS {creator} -> {receiver} -> {creator}: SQLite v{version} handoff", flush=True)
                print("PASS both backends conform to the milestone-zero acceptance contract")
            else:
                print("SQLite handoff checks require both binaries.")
    except (CheckFailed, OSError, sqlite3.Error, subprocess.SubprocessError, http.client.HTTPException) as error:
        parser.exit(1, f"FAIL: {error}\n")


if __name__ == "__main__":
    main()
