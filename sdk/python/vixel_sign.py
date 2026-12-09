"""Zero-dependency HMAC-SHA256 URL signer for Vixel proxy paths."""

import base64
import hashlib
import hmac


def sign_payload(secret: str, payload: str) -> str:
    """Compute the unpadded URL-safe Base64 HMAC-SHA256 signature for `<options>/<source>`."""
    trimmed = payload.lstrip("/")
    digest = hmac.new(
        secret.encode("utf-8"),
        trimmed.encode("utf-8"),
        hashlib.sha256,
    ).digest()
    return base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")


def sign_proxy_path(secret: str, options: str, source: str) -> str:
    """Build a signed Vixel proxy path `/px/<sig>/<options>/<source>`."""
    clean_options = options.strip("/")
    clean_source = source.lstrip("/")
    payload = f"{clean_options}/{clean_source}"
    sig = sign_payload(secret, payload)
    return f"/px/{sig}/{payload}"


def sign_proxy_url(base_url: str, secret: str, options: str, source: str) -> str:
    """Build a full signed Vixel proxy URL from a base origin."""
    return f"{base_url.rstrip('/')}{sign_proxy_path(secret, options, source)}"
