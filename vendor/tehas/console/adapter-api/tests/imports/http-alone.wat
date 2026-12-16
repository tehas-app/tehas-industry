;; A component that imports http alone: the type owner and the log are the
;; world's, never owed (tests/laws/imports.rs).
(component
  (import "tehas:adapter/http@2.0.0" (instance (export "request" (func (param "req" string) (result u32)))))
)
