//! The numbers.

use managers::{MatterNo, QuestionNo, RecordNo};

#[test]
fn a_number_is_never_zero() {
    assert_eq!(RecordNo::new(0), None);
    assert_eq!(MatterNo::new(0), None);
    assert_eq!(QuestionNo::new(0), None);
    assert_eq!(RecordNo::new(7).map(RecordNo::get), Some(7));
    assert!(RecordNo::new(7) < RecordNo::new(8));
}
