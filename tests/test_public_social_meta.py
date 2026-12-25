from public_metadata_fixture import BODY, ORIGIN, TITLE, PublicMetadataCase


class SocialMetadataTests(PublicMetadataCase):
    def test_public_metadata_is_escaped_and_previews_omit_it(self):
        with self.site():
            self.assertEqual(self.article().meta, {
                "viewport": "width=device-width, initial-scale=1",
                "og:type": "article", "og:title": TITLE, "og:description": BODY,
                "description": BODY,
                "og:url": ORIGIN + "/articles/published", "twitter:card": "summary",
            })
            self.assertFalse(any(k.startswith(("og:", "twitter:")) for k in self.preview().meta))
