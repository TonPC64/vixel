# Vixel URL-Signing SDKs

Zero-dependency HMAC-SHA256 URL-signing modules for Vixel's `/px/{sig}/{options}/{source}` proxy endpoint, verified against `vixel-server sign` golden vectors in [`vectors.json`](vectors.json).

## TypeScript / Node.js (`@tonpc64/vixel-sdk`)

Copy [`typescript/vixel-sdk.ts`](typescript/vixel-sdk.ts) (or [`typescript/vixel-sdk.mjs`](typescript/vixel-sdk.mjs)) into your project:

```ts
import { signProxyUrl } from "./vixel-sdk";

const url = signProxyUrl(
  "https://img.example.com",
  process.env.VIXEL_SIGN_KEY!,
  "300x200,smart,q82",
  "https://picsum.photos/id/1025/1600/1200.jpg",
);
```

Run tests:
```sh
node --test sdk/typescript/vixel-sdk.test.mjs
```

## Go (`github.com/TonPC64/vixel/sdk/go`)

Import `github.com/TonPC64/vixel/sdk/go` (`package vixelsdk`) or copy [`go/vixelsdk.go`](go/vixelsdk.go):

```go
url := vixelsdk.SignProxyURL(
    "https://img.example.com",
    os.Getenv("VIXEL_SIGN_KEY"),
    "300x200,smart,q82",
    "https://picsum.photos/id/1025/1600/1200.jpg",
)
```

Run tests:
```sh
(cd sdk/go && go test ./...)
```

## Python (`vixel-sdk`)

Copy [`python/vixel_sdk.py`](python/vixel_sdk.py) into your project (or install via `pip install ./sdk/python`):

```python
from vixel_sdk import sign_proxy_url

url = sign_proxy_url(
    "https://img.example.com",
    os.environ["VIXEL_SIGN_KEY"],
    "300x200,smart,q82",
    "https://picsum.photos/id/1025/1600/1200.jpg",
)
```

Run tests:
```sh
python3 -m unittest discover -s sdk/python -p "test_*.py"
```
