;; A component that imports an interface of the world's package the world
;; does not import yet, the ledger of a later minor: the package alone is
;; no warrant (tests/laws/imports.rs).
(component
  (import "tehas:adapter/outcome@3.0.0" (instance))
  (import "tehas:adapter/http@3.0.0" (instance (export "request" (func (param "req" string) (result u32)))))
  (import "tehas:adapter/ledger@3.0.0" (instance (export "spend" (func (param "pool" string) (result string)))))
)
