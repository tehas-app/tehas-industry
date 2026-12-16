;; A component whose http is of a version the host does not link
;; (tests/laws/imports.rs).
(component
  (import "tehas:adapter/http@2.1.0" (instance (export "request" (func (param "req" string) (result u32)))))
)
