#!/bin/sh
# Makes the adapter listener's test certificates, once, for the gateway's
# tests: a server certificate for localhost and 127.0.0.1, and five client
# certificates, a and b (one factory's current and next), c (no factory's)
# and d and e (the bench's two rows of the workshop). Each is self-signed with a P-256
# key and valid for 100 years.
# For the fake supplier the listener forwards to: a test CA
# (supplier-ca.pem, whose key is not kept), the supplier's certificate for
# supplier.test and its subdomains and for the hosts of the shipped entry,
# signed by it (supplier.pem and .key), and a self-signed certificate for
# the same names that chains to no root the listener takes
# (supplier-rogue.pem and .key).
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
for c in a b c d e; do
	cert "client-$c" "/CN=adapter test client $c"
	openssl x509 -in "client-$c.pem" -pubkey -noout |
		openssl pkey -pubin -outform DER |
		openssl dgst -sha256 -r | cut -d' ' -f1 >"client-$c.spki"
done
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
	-keyout supplier-ca.key -out supplier-ca.pem -days "$days" \
	-subj "/CN=adapter test supplier CA" \
	-addext "basicConstraints=critical,CA:TRUE" \
	-addext "keyUsage=critical,keyCertSign,cRLSign" 2>/dev/null
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
	-keyout supplier.key -out supplier.csr -subj "/CN=supplier.test" 2>/dev/null
printf '%s\n' "subjectAltName=DNS:supplier.test,DNS:*.supplier.test,\
DNS:api.github.com,DNS:assets.githubusercontent.com,\
DNS:release-assets.githubusercontent.com,\
DNS:objects.githubusercontent.com,DNS:github.com" \
	"basicConstraints=critical,CA:FALSE" "keyUsage=critical,digitalSignature" \
	"extendedKeyUsage=serverAuth" >supplier.ext
openssl x509 -req -in supplier.csr -CA supplier-ca.pem -CAkey supplier-ca.key \
	-set_serial 2 -days "$days" -extfile supplier.ext -out supplier.pem 2>/dev/null
rm supplier-ca.key supplier.csr supplier.ext
cert supplier-rogue "/CN=supplier.test" \
	-addext "subjectAltName=DNS:supplier.test,DNS:*.supplier.test"
