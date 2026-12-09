import json
from pathlib import Path
import unittest

from vixel_sign import sign_payload, sign_proxy_path, sign_proxy_url


class VixelSignGoldenTests(unittest.TestCase):
    def test_golden_vectors(self) -> None:
        vectors_path = Path(__file__).resolve().parent.parent / "vectors.json"
        vectors = json.loads(vectors_path.read_text(encoding="utf-8"))
        for v in vectors:
            clean_opts = v["options"].strip("/")
            clean_src = v["source"].lstrip("/")
            self.assertEqual(
                sign_payload(v["key"], f"{clean_opts}/{clean_src}"),
                v["signature"],
                v["name"],
            )
            self.assertEqual(
                sign_proxy_path(v["key"], v["options"], v["source"]),
                v["path"],
                v["name"],
            )
            self.assertEqual(
                sign_proxy_url(
                    "https://cdn.example.com/", v["key"], v["options"], v["source"]
                ),
                f"https://cdn.example.com{v['path']}",
                v["name"],
            )


if __name__ == "__main__":
    unittest.main()
