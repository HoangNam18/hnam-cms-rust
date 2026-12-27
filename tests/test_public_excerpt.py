import json
import os
import tempfile
import unittest
from pathlib import Path

from acceptance import cli, publish, request, save_draft, server


class PublicExcerptTests(unittest.TestCase):
    def test_index_excerpts_use_the_published_revision(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            db = root / "cms.db"
            body = root / "article.txt"
            body.write_text("News & <notes>\n\t" + "đ" * 200, encoding="utf-8")
            save_draft(binary, db, "excerpt", "An excerpt", body)
            publish(binary, db, "excerpt")
            body.write_text("Private edit", encoding="utf-8")
            lock = json.loads(cli(binary, db, "revisions", "-slug", "excerpt"))["lock_version"]
            cli(binary, db, "edit", "-slug", "excerpt", "-title", "Draft title",
                "-file", str(body), "-version", str(lock))
            save_draft(binary, db, "draft", "Private article", body)
            with server(binary, db, root / "server.log") as port:
                html = request(port, "/", 200, "no-cache")
                self.assertIn("<p>News &amp; &lt;notes&gt; " + "đ" * (159 - len("News & <notes> ")) + "…</p>", html)
                self.assertNotIn("Private edit", html)
                self.assertNotIn("Draft title", html)
                self.assertNotIn("/articles/draft", html)
