import http.client
import json
import os
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

from acceptance import cli, publish, save_draft, server


def fetch(port, path, method="GET", candidate=None):
    headers = {"If-None-Match": candidate} if candidate is not None else {}
    with closing(http.client.HTTPConnection("127.0.0.1", port)) as connection:
        connection.request(method, path, headers=headers)
        response = connection.getresponse()
        return response.status, response.getheader("ETag"), response.getheader("Cache-Control"), response.read()


class PublicETagTests(unittest.TestCase):
    def test_validators_follow_rendered_public_content(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            db = root / "cms.db"
            source = root / "body.txt"
            source.write_text("First public revision", encoding="utf-8")
            save_draft(binary, db, "cache", "Cache test", source)
            publish(binary, db, "cache")
            with server(binary, db, root / "server.log") as port:
                for path in ("/", "/articles/cache"):
                    status, tag, cache, html = fetch(port, path)
                    self.assertEqual((status, cache), (200, "no-cache"))
                    self.assertTrue(tag.startswith('W/"') and tag.endswith('"'))
                    self.assertTrue(html)
                    self.assertEqual(fetch(port, path, method="HEAD"), (200, tag, cache, b""))
                    for candidate in (tag, tag.removeprefix("W/"), f'"other,tag", {tag}', "*"):
                        for method in ("GET", "HEAD"):
                            self.assertEqual(fetch(port, path, method, candidate), (304, tag, cache, b""))
                    self.assertEqual(fetch(port, path, candidate='"miss"'), (200, tag, cache, html))
                path = "/articles/cache"
                old_tag = fetch(port, path)[1]
                source.write_text("Second public revision", encoding="utf-8")
                lock = json.loads(cli(binary, db, "revisions", "-slug", "cache"))["lock_version"]
                cli(binary, db, "edit", "-slug", "cache", "-title", "Cache test",
                    "-file", str(source), "-version", str(lock))
                self.assertEqual(fetch(port, path, candidate=old_tag)[0], 304)
                publish(binary, db, "cache")
                status, new_tag, cache, content = fetch(port, path, candidate=old_tag)
                self.assertEqual((status, cache), (200, "no-cache"))
                self.assertNotEqual(old_tag, new_tag)
                self.assertIn(b"Second public revision", content)
                self.assertEqual(fetch(port, "/articles/missing", candidate="*")[:3],
                                 (404, None, "no-store"))
