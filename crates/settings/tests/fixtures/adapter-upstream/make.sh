#!/bin/sh
# Makes the adapter listener's test server certificates, once, for the
# settings' tests of the upstream a factory is given (#1773): each
# self-signed with a P-256 key and valid for 100 years.
#   current.pem    gw.example.org, the listener's certificate
#   next.pem       gw.example.org, another key: the next certificate
#   same-key.pem   gw.example.org, current's key again
#   other.pem      other.example.org alone
#   wildcard.pem   *.example.org alone
#   both.pem       gw.example.org and *.example.org
#   cn-only.pem    a common name of gw.example.org and no subjectAltName
# The keys are not kept: the settings read certificates alone. Each .spki
# is the sha256 of its certificate's subject public key in lower case hex,
# as openssl computes it, so the tests check the settings' own reading
# against it.
#
# Run from this directory: sh make.sh
set -eu
days=36500
cert() {
	name=$1
	key=$2
	subj=$3
	shift 3
	if [ ! -f "$key.key" ]; then
		openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out "$key.key" 2>/dev/null
	fi
	openssl req -x509 -key "$key.key" -out "$name.pem" -days "$days" -subj "$subj" "$@" 2>/dev/null
}
cert current current "/CN=gw.example.org" -addext "subjectAltName=DNS:gw.example.org"
cert next next "/CN=gw.example.org" -addext "subjectAltName=DNS:gw.example.org"
cert same-key current "/CN=gw.example.org" -addext "subjectAltName=DNS:gw.example.org"
cert other other "/CN=other.example.org" -addext "subjectAltName=DNS:other.example.org"
cert wildcard wildcard "/CN=*.example.org" -addext "subjectAltName=DNS:*.example.org"
cert both both "/CN=gw.example.org" -addext "subjectAltName=DNS:gw.example.org,DNS:*.example.org"
cert cn-only cn-only "/CN=gw.example.org"
for c in current next; do
	openssl x509 -in "$c.pem" -pubkey -noout |
		openssl pkey -pubin -outform DER |
		openssl dgst -sha256 -r | cut -d' ' -f1 >"$c.spki"
done
rm -f ./*.key
