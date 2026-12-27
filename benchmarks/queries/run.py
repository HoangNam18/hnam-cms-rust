"""Run a paired SQL comparison against a disposable SQLite database."""
import argparse
import concurrent.futures
import re
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import closing
from pathlib import Path

HERE = Path(__file__).resolve().parent
CONTENT = HERE.parents[1] / "crates/cms/src"


def seed(db, size):
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("PRAGMA foreign_keys=ON")
    db.executescript((CONTENT / "schema.sql").read_text())
    db.execute("""
        WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<?)
        INSERT INTO articles
        SELECT i, printf('post-%08d',i),
          CASE WHEN i%3=0 THEN 'Common title' ELSE 'Tin tức' END,
          CASE WHEN i%7=0 THEN 'common body' ELSE 'Other text' END,
          CASE WHEN i%5<>0 THEN 1700000000+i/4 END
        FROM ids""", (size,))
    for migration in ("revisions", "auth", "editorial", "withdrawals", "schedules", "translations"):
        db.executescript((CONTENT / (migration + ".sql")).read_text())
    # A private revision on an already published article must never be selected.
    db.execute("""INSERT INTO article_revisions(article_id,title,body)
                  VALUES(1,'private','private')""")
    db.execute("UPDATE articles SET draft_revision_id=last_insert_rowid() WHERE id=1")
    db.commit()


def sources(folder):
    source = (CONTENT / "content.rs").read_text()
    query = re.search(r'SELECT a\.slug, r\.title, a\.published_at, a\.language, a\.translation_id\s+FROM articles a '
                      r'JOIN article_revisions r ON r\.id = a\.published_revision_id\s+'
                      r'WHERE a\.published_revision_id IS NOT NULL ORDER BY a\.published_at DESC, a\.slug(?=[`"])',
                      source)
    if not query:
        raise RuntimeError("Review the changed public listing SQL before benchmarking")
    (folder / "list.sql").write_text(query.group())
    (folder / "admin.sql").write_text((CONTENT / "list.sql").read_text())
    (folder / "public.sql").write_text((HERE / "search.sql").read_text())


def edits(cms, folder, stop):
    (folder / "body").write_text("Private edit")
    version = 1
    while not stop.is_set():
        subprocess.run([cms, "--db", "fixture.db", "edit", "--slug", "post-00000005",
                        "--version", str(version), "--title", "Background", "--file", "body"],
                       cwd=folder, check=True, stdout=subprocess.DEVNULL, timeout=30)
        version += 1
        stop.wait(0.1)
    return version - 1


def exercise(args, folder, db):
    public = (folder / "public.sql").read_text()
    if db.execute(public, ("private",)).fetchone() is not None:
        raise RuntimeError("Private draft leaked into public search")
    if len(db.execute(public, ("common",)).fetchall()) != min(50, db.execute(
            "SELECT count(*) FROM articles WHERE published_at IS NOT NULL "
            "AND (id%3=0 OR id%7=0)").fetchone()[0]):
        raise RuntimeError("Unexpected common search result count")
    cmd = [args.binary, str(args.samples)]
    if not args.cms:
        subprocess.run(cmd, cwd=folder, check=True)
        return
    # Publish a different article once, then keep the worker polling during reads.
    db.execute("INSERT INTO users VALUES(1,'bench','publisher',zeroblob(16),zeroblob(32),0)")
    db.execute("""INSERT INTO publication_jobs
                  (article_id,revision_id,draft_version,actor_id,due_at,available_at)
                  VALUES(10,10,1,1,1,1)""")
    db.commit()
    stop = threading.Event()
    with subprocess.Popen([args.cms, "--db", "fixture.db", "worker"], cwd=folder,
                          stdout=subprocess.DEVNULL) as worker:
        try:
            for _ in range(200):
                if db.execute("SELECT status FROM publication_jobs").fetchone()[0] == "published":
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("Worker did not publish the fixture")
            with concurrent.futures.ThreadPoolExecutor(1) as pool:
                saves = pool.submit(edits, args.cms, folder, stop)
                try:
                    subprocess.run(cmd, cwd=folder, check=True)
                finally:
                    stop.set()
                count = saves.result()
                if not count or worker.poll() is not None:
                    raise RuntimeError("Background load unavailable")
                print(f"Draft saves: {count}", file=sys.stderr)
        finally:
            worker.terminate()
            worker.wait(timeout=15)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=lambda s: Path(s).resolve())
    parser.add_argument("--cms", type=lambda s: Path(s).resolve())
    parser.add_argument("--rows", type=int, default=10000)
    parser.add_argument("--samples", type=int, default=30)
    args = parser.parse_args()
    if args.rows < 100 or args.samples < 1:
        parser.error("Require at least 100 articles and one sample")
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        sources(folder)
        with closing(sqlite3.connect(folder / "fixture.db")) as db:
            seed(db, args.rows)
            print("query,term,variant,build_p95_ns,build_allocs,read_p95_ns", flush=True)
            exercise(args, folder, db)
