package vixelsign

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"strings"
)

// SignPayload computes the unpadded URL-safe Base64 HMAC-SHA256 signature over "<options>/<source>".
func SignPayload(secret, payload string) string {
	trimmed := strings.TrimLeft(payload, "/")
	mac := hmac.New(sha256.New, []byte(secret))
	mac.Write([]byte(trimmed))
	return base64.RawURLEncoding.EncodeToString(mac.Sum(nil))
}

// SignProxyPath returns "/px/<sig>/<options>/<source>".
func SignProxyPath(secret, options, source string) string {
	cleanOptions := strings.TrimRight(strings.TrimLeft(options, "/"), "/")
	cleanSource := strings.TrimLeft(source, "/")
	payload := cleanOptions + "/" + cleanSource
	sig := SignPayload(secret, payload)
	return "/px/" + sig + "/" + payload
}

// SignProxyURL returns a full signed URL using baseURL (e.g. "https://img.example.com").
func SignProxyURL(baseURL, secret, options, source string) string {
	return strings.TrimRight(baseURL, "/") + SignProxyPath(secret, options, source)
}
