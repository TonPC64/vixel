# Vixel URL-Signing SDKs

Zero-dependency, single-file HMAC-SHA256 URL-signing modules for Vixel's `/px/{sig}/{options}/{source}` proxy endpoint, verified against `vixel-server sign` golden vectors in [`vectors.json`](vectors.json).

## TypeScript / Node.js

Copy [`typescript/vixel-sign.ts`](typescript/vixel-sign.ts) (or [`typescript/vixel-sign.mjs`](typescript/vixel-sign.mjs)) into your project:

```ts
import { signProxyUrl } from "./vixel-sign";

const url = signProxyUrl(
  "https://img.example.com",
  process.env.VIXEL_SIGN_KEY!,
  "300x200,smart,q82",
  "https://picsum.photos/id/1025/1600/1200.jpg",
);
```

Run tests:
```sh
node --test sdk/typescript/vixel-sign.test.mjs
```

## Go

Import `github.com/TonPC64/vixel/sdk/go` or copy [`go/vixelsign.go`](go/vixelsign.go):

```go
url := vixelsign.SignProxyURL(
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

## Python

Copy [`python/vixel_sign.py`](python/vixel_sign.py) into your project:

```python
from vixel_sign import sign_proxy_url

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
