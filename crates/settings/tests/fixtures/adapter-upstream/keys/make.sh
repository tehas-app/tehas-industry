#!/bin/sh
# Makes one test server certificate of each key type, once, for the
# settings' law that a certificate whose key, as the certificate shows it,
# is not one the load takes is refused at load (#1773). The adapter
# listener's provider is ring's in rustls, which serves two prime RSA keys
# of 2048, 3072 or 4096 bits with an odd public exponent of 65537 to
# 2^33 - 1, ECDSA P-256 and P-384 written uncompressed, and Ed25519; the
# load checks what a certificate shows of these, not how an RSA key was
# made, so it does not refuse every key the listener cannot serve. Each
# certificate here names gw.example.org, is self-signed and valid for 100
# years.
#   served:   ed25519 p256 p384 rsa2048 rsa3072 rsa4096
#   refused:  ed448 p521 dsa secp256k1 rsa1024 rsa2047 rsa2560 rsa3584
#             rsa8192 rsa-pss rsa-e3 p256-compressed
# The keys are kept, test only, so the gateway's tests check that its
# listener serves exactly the served ones. Each served one's .spki is the
# sha256 of its subject public key in lower case hex, as openssl computes
# it.
#
# Run from this directory: sh make.sh
set -eu
days=36500
cert() {
	name=$1
	shift
	openssl genpkey "$@" -out "$name.key" 2>/dev/null
	req "$name"
}
# The certificate of the key in $1.key.
req() {
	name=$1
	openssl req -x509 -key "$name.key" -out "$name.pem" -days "$days" \
		-subj "/CN=gw.example.org" -addext "subjectAltName=DNS:gw.example.org" 2>/dev/null
}
cert ed25519 -algorithm ED25519
cert p256 -algorithm EC -pkeyopt ec_paramgen_curve:P-256
cert p384 -algorithm EC -pkeyopt ec_paramgen_curve:P-384
cert rsa2048 -algorithm RSA -pkeyopt rsa_keygen_bits:2048
cert rsa4096 -algorithm RSA -pkeyopt rsa_keygen_bits:4096
cert ed448 -algorithm ED448
cert p521 -algorithm EC -pkeyopt ec_paramgen_curve:P-521
openssl genpkey -genparam -algorithm DSA -pkeyopt dsa_paramgen_bits:2048 -out dsa.param 2>/dev/null
cert dsa -paramfile dsa.param
rm -f dsa.param
cert secp256k1 -algorithm EC -pkeyopt ec_paramgen_curve:secp256k1
cert rsa1024 -algorithm RSA -pkeyopt rsa_keygen_bits:1024
cert rsa8192 -algorithm RSA -pkeyopt rsa_keygen_bits:8192
cert rsa-pss -algorithm RSA-PSS -pkeyopt rsa_keygen_bits:2048
cert rsa2047 -algorithm RSA -pkeyopt rsa_keygen_bits:2047
cert rsa2560 -algorithm RSA -pkeyopt rsa_keygen_bits:2560
cert rsa3072 -algorithm RSA -pkeyopt rsa_keygen_bits:3072
cert rsa3584 -algorithm RSA -pkeyopt rsa_keygen_bits:3584
cert rsa-e3 -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -pkeyopt rsa_keygen_pubexp:3
openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 2>/dev/null |
	openssl pkey -ec_conv_form compressed -out p256-compressed.key 2>/dev/null
req p256-compressed
for c in ed25519 p256 p384 rsa2048 rsa3072 rsa4096; do
	openssl x509 -in "$c.pem" -pubkey -noout |
		openssl pkey -pubin -outform DER |
		openssl dgst -sha256 -r | cut -d' ' -f1 >"$c.spki"
done
