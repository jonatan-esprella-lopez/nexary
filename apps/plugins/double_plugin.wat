(module
  (import "nex" "log_i64" (func $log (param i64)))
  (func (export "double_and_log") (param $x i64) (result i64)
    (call $log (local.get $x))
    (i64.mul (local.get $x) (i64.const 2))
  )
)
