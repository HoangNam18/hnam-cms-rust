from datetime import datetime

from public_metadata_fixture import ORIGIN, TITLE, PublicMetadataCase


class ArticleJsonLdTests(PublicMetadataCase):
    def test_public_jsonld_is_valid_and_previews_omit_it(self):
        with self.site():
            [article] = self.article().structured
            self.assertEqual({k: article[k] for k in ("@context", "@type", "headline", "url")}, {
                "@context": "https://schema.org", "@type": "Article",
                "headline": TITLE, "url": ORIGIN + "/articles/published",
            })
            self.assertIsNotNone(datetime.strptime(article["datePublished"], "%Y-%m-%dT%H:%M:%S%z").tzinfo)
            self.assertEqual(self.preview().structured, [])
