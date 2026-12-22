import re
import secrets
import sqlite3
import tempfile
import unittest
import os
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path
from threading import Barrier
from urllib.request import urlopen

from scheduled_publication import expect, server


class ConcurrentEditorialTests(unittest.TestCase):
    def test_concurrent_readers_see_only_complete_public_revisions(self):
        binary = str(Path(os.environ["CMS_TEST_BIN"]).resolve())
        password = secrets.token_hex(16)
        slug = "concurrent"
        article = f"/api/v1/articles/{slug}"
        with tempfile.TemporaryDirectory() as directory:
            db = Path(directory) / "cms.db"
            with server(binary, db, password) as url, ThreadPoolExecutor(max_workers=6) as pool:
                headers, _ = expect(url, "/api/v1/auth/login", 200, "POST",
                                    {"username": "publisher", "password": password})
                cookie = headers["Set-Cookie"].split(";", 1)[0]

                def api(route, status, method="GET", data=None):
                    return expect(url, route, status, method, data, cookie)

                def publish(record, status=204):
                    api(article + "/publish", status, "POST", {
                        "version": record["lock_version"], "revision": record["draft_revision_id"],
                    })

                def read_public(allowed):
                    with urlopen(url + f"/articles/{slug}", timeout=10) as reply:
                        self.assertEqual(reply.status, 200)
                        html = reply.read().decode()
                    title = re.search(r"<h1>Published token (\d+)</h1>", html)
                    body = re.search(r"Body token (\d+)", html)
                    self.assertIsNotNone(title, html)
                    self.assertIsNotNone(body, html)
                    self.assertEqual(title[1], body[1], html)
                    self.assertIn(int(title[1]), allowed)
                    self.assertNotIn("Discard this draft", html)
                    with urlopen(url + "/", timeout=10) as index:
                        self.assertEqual(index.status, 200)
                        html = index.read().decode()
                    self.assertIn(f'href="/articles/{slug}"', html)
                    self.assertNotIn("Discard this draft", html)

                api("/api/v1/articles", 201, "POST", {
                    "slug": slug, "title": "Published token 0", "body": "Body token 0",
                })
                publish(api(article, 200))
                rounds = 8
                for number in range(1, rounds + 1):
                    before = api(article, 200)
                    racing = Barrier(6, timeout=10)

                    def save(label, body):
                        racing.wait()
                        try:
                            api(article + "/draft", 204, "PUT", {
                                "title": label, "body": body, "version": before["lock_version"],
                            })
                            return 204
                        except AssertionError as error:
                            # The HTTP helper asserts the real status. Only an optimistic conflict is expected.
                            self.assertEqual(error.args[0][:2], (article + "/draft", 409))
                            return 409

                    def read_during_save():
                        racing.wait()
                        read_public({number - 1})

                    results = [
                        pool.submit(save, "Discard this draft A", "Never public A"),
                        pool.submit(save, "Discard this draft B", "Never public B"),
                        *[pool.submit(read_during_save) for _ in range(4)],
                    ]
                    self.assertEqual(sorted(f.result(timeout=15) for f in results[:2]), [204, 409])
                    for future in results[2:]:
                        future.result(timeout=15)
                    publish(before, 409)
                    after_race = api(article, 200)
                    api(article + "/draft", 204, "PUT", {
                        "title": f"Published token {number}", "body": f"Body token {number}",
                        "version": after_race["lock_version"],
                    })
                    current = api(article, 200)
                    read_public({number - 1})
                    publishing = Barrier(5, timeout=10)

                    def publish_while_reading():
                        publishing.wait()
                        publish(current)

                    def read_during_publication():
                        publishing.wait()
                        read_public({number - 1, number})

                    readers = [pool.submit(read_during_publication) for _ in range(4)]
                    writer = pool.submit(publish_while_reading)
                    writer.result(timeout=15)
                    for future in readers:
                        future.result(timeout=15)
                    read_public({number})

                with closing(sqlite3.connect(db)) as sql:
                    self.assertEqual(sql.execute("PRAGMA integrity_check").fetchall(), [("ok",)])
                    self.assertEqual(sql.execute("PRAGMA foreign_key_check").fetchall(), [])
                    self.assertEqual(sql.execute("SELECT count(*) FROM publication_events").fetchone(), (rounds + 1,))
