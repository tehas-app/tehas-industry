;; A component with no http: it could not reach its site (tests/laws/imports.rs).
(component
  (import "tehas:adapter/outcome@3.0.0" (instance))
  (import "tehas:adapter/log@3.0.0" (instance (export "log" (func (param "line" string)))))
)
