import os
import tempfile
from pathlib import Path

from acceptance import cli
from public_metadata_fixture import ORIGIN, Metadata, PublicMetadataCase


class CanonicalTests(PublicMetadataCase):
    def test_published_canonical_uses_validated_origin(self):
        with self.site():
            self.assertEqual(self.article().canonical, [ORIGIN + "/articles/published"])
            self.assertEqual(self.preview().canonical, [])
            status, _, index = self.fetch("/")
            self.assertEqual(status, 200)
            self.assertEqual(Metadata(index.decode()).canonical, [])
        with self.site(origin=None):
            self.assertEqual(self.article().canonical, [self.url + "/articles/published"])

    def test_invalid_origin_is_rejected_at_startup(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            cli(binary, Path(directory) / "cms.db", "serve", "-addr", "127.0.0.1:0",
                "-origin", "https://cms.example.org/path", succeeds=False)
