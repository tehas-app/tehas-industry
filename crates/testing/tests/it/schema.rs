//! The check of a value against a JSON Schema.

use serde_json::json;
use testing::check;

#[test]
fn a_list_over_its_most_is_told() {
    let schema = json!({"type": "array", "maxItems": 2});
    assert_eq!(check(&schema, &json!([1, 2])), Vec::<String>::new());
    assert_eq!(check(&schema, &json!([1, 2, 3])).len(), 1);
    // A bound that is no number bounds nothing, and is not passed over.
    let odd = json!({"maxItems": "2"});
    assert_eq!(check(&odd, &json!([])).len(), 1);
}
