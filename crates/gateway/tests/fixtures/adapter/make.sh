#!/bin/sh
# Makes the adapter listener's test certificates, once, for the gateway's
# tests: a server certificate for localhost and 127.0.0.1, and three client
# certificates, a and b (one factory's current and next) and c (no
# factory's). Each is self-signed with a P-256 key and valid for 100 years.
# Test only: nothing here is used outside crates/gateway's tests. Each
# client's .spki is the sha256 of its subject public key in lower-case hex,
# as openssl computes it, so the tests check the gateway's own reading
# against it.
#
# Run from this directory: sh make.sh
set -eu
days=36500
cert() {
	name=$1
	subj=$2
	shift 2
	openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
		-keyout "$name.key" -out "$name.pem" -days "$days" -subj "$subj" "$@" 2>/dev/null
}
cert server "/CN=localhost" -addext "subjectAltName=DNS:localhost,IP:127.0.0.1"
for c in a b c; do
	cert "client-$c" "/CN=adapter test client $c"
	openssl x509 -in "client-$c.pem" -pubkey -noout |
		openssl pkey -pubin -outform DER |
		openssl dgst -sha256 -r | cut -d' ' -f1 >"client-$c.spki"
done
