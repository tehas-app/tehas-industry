use concierge::limits::{
    self, ADDRESS_CONVERSATIONS, ADDRESS_FILED, ADDRESS_WINDOW_MESSAGES, CONVERSATION_TOKENS,
    Count, MESSAGE_CHARS, Refusal, TURN_RESULT_BYTES, may_call, may_file, may_send,
};
use settings::Limits;

fn l() -> Limits {
    Limits::default()
}

fn send(c: &Count) -> Result<(), Refusal> {
    may_send(&l(), c, false, 10)
}

fn open(c: &Count) -> Result<(), Refusal> {
    may_send(&l(), c, true, 10)
}

#[test]
fn nothing_used_passes() {
    assert_eq!(send(&Count::default()), Ok(()));
    assert_eq!(open(&Count::default()), Ok(()));
    assert_eq!(may_file(&l(), &Count::default()), Ok(()));
}

#[test]
fn a_call_stops_at_the_chat_s_cap() {
    let under = Count {
        tokens: CONVERSATION_TOKENS - 1,
        ..Count::default()
    };
    let at = Count {
        tokens: CONVERSATION_TOKENS,
        ..Count::default()
    };
    assert_eq!(may_call(&l(), &under), Ok(()));
    assert_eq!(may_call(&l(), &at), Err(Refusal::ConversationFull));
}

#[test]
fn a_call_stops_at_the_factory_s_day() {
    let at = Count {
        factory_tokens: l().tokens_per_day,
        ..Count::default()
    };
    assert_eq!(may_call(&l(), &at), Err(Refusal::FactoryDay));
}

#[test]
fn a_call_looks_at_tokens_and_nothing_else() {
    // The message was taken: its other limits were read when it was.
    let c = Count {
        address_window: u32::MAX,
        address_conversations: u32::MAX,
        factory_conversations: u32::MAX,
        messages: u32::MAX,
        ..Count::default()
    };
    assert_eq!(may_call(&l(), &c), Ok(()));
}

#[test]
fn a_turn_reads_one_whole_issue_and_not_two() {
    // Body, five comments, title and labels at their limits, as `issue` gives.
    let issue = 4_000 + 5 * 1_000 + 300;
    assert!(TURN_RESULT_BYTES > issue);
    assert!(TURN_RESULT_BYTES < 2 * issue);
}

#[test]
fn a_message_of_1000_chars_passes_and_1001_does_not() {
    let c = Count::default();
    assert_eq!(MESSAGE_CHARS, 1000);
    assert_eq!(may_send(&l(), &c, false, 1000), Ok(()));
    assert_eq!(may_send(&l(), &c, false, 1001), Err(Refusal::TooLong));
}

#[test]
fn at_ten_messages_the_address_waits() {
    let under = Count {
        address_window: ADDRESS_WINDOW_MESSAGES - 1,
        ..Count::default()
    };
    let at = Count {
        address_window: ADDRESS_WINDOW_MESSAGES,
        ..Count::default()
    };
    assert_eq!(send(&under), Ok(()));
    assert_eq!(send(&at), Err(Refusal::AddressRate));
}

#[test]
fn at_five_conversations_the_address_comes_back_tomorrow() {
    let under = Count {
        address_conversations: ADDRESS_CONVERSATIONS - 1,
        ..Count::default()
    };
    let at = Count {
        address_conversations: ADDRESS_CONVERSATIONS,
        ..Count::default()
    };
    assert_eq!(open(&under), Ok(()));
    assert_eq!(open(&at), Err(Refusal::AddressConversations));
}

#[test]
fn at_the_day_s_conversations_the_factory_is_done() {
    let under = Count {
        factory_conversations: l().conversations_per_day - 1,
        ..Count::default()
    };
    let at = Count {
        factory_conversations: l().conversations_per_day,
        ..Count::default()
    };
    assert_eq!(open(&under), Ok(()));
    assert_eq!(open(&at), Err(Refusal::FactoryDay));
}

#[test]
fn at_twelve_messages_the_conversation_is_full() {
    let under = Count {
        messages: l().messages_per_conversation - 1,
        ..Count::default()
    };
    let at = Count {
        messages: l().messages_per_conversation,
        ..Count::default()
    };
    assert_eq!(send(&under), Ok(()));
    assert_eq!(send(&at), Err(Refusal::ConversationFull));
}

#[test]
fn at_the_conversation_s_tokens_it_is_full() {
    let under = Count {
        tokens: CONVERSATION_TOKENS - 1,
        ..Count::default()
    };
    let at = Count {
        tokens: CONVERSATION_TOKENS,
        ..Count::default()
    };
    assert_eq!(send(&under), Ok(()));
    assert_eq!(send(&at), Err(Refusal::ConversationFull));
}

#[test]
fn at_the_factory_s_tokens_the_day_is_done() {
    let under = Count {
        factory_tokens: l().tokens_per_day - 1,
        ..Count::default()
    };
    let at = Count {
        factory_tokens: l().tokens_per_day,
        ..Count::default()
    };
    assert_eq!(send(&under), Ok(()));
    assert_eq!(send(&at), Err(Refusal::FactoryDay));
}

#[test]
fn set_limits_are_the_ones_used() {
    let tight = Limits {
        tokens_per_day: 10,
        conversations_per_day: 1,
        filed_per_day: 1,
        messages_per_conversation: 1,
    };
    let c = Count {
        messages: 1,
        ..Count::default()
    };
    assert_eq!(
        may_send(&tight, &c, false, 1),
        Err(Refusal::ConversationFull)
    );
    let c = Count {
        factory_tokens: 10,
        ..Count::default()
    };
    assert_eq!(may_send(&tight, &c, false, 1), Err(Refusal::FactoryDay));
    let c = Count {
        factory_conversations: 1,
        ..Count::default()
    };
    assert_eq!(may_send(&tight, &c, true, 1), Err(Refusal::FactoryDay));
    let c = Count {
        factory_filed: 1,
        ..Count::default()
    };
    assert_eq!(may_file(&tight, &c), Err(Refusal::FactoryDay));
}

#[test]
fn first_refusal_wins() {
    let mut c = Count {
        address_window: u32::MAX,
        address_conversations: u32::MAX,
        address_filed: u32::MAX,
        factory_conversations: u32::MAX,
        factory_tokens: u64::MAX,
        factory_filed: u32::MAX,
        messages: u32::MAX,
        tokens: u64::MAX,
    };
    assert_eq!(may_send(&l(), &c, true, 1001), Err(Refusal::TooLong));
    assert_eq!(may_send(&l(), &c, true, 1), Err(Refusal::AddressRate));
    c.address_window = 0;
    assert_eq!(
        may_send(&l(), &c, true, 1),
        Err(Refusal::AddressConversations)
    );
    c.address_conversations = 0;
    assert_eq!(may_send(&l(), &c, true, 1), Err(Refusal::FactoryDay));
    c.factory_conversations = 0;
    assert_eq!(may_send(&l(), &c, true, 1), Err(Refusal::ConversationFull));
    c.messages = 0;
    assert_eq!(may_send(&l(), &c, true, 1), Err(Refusal::ConversationFull));
    c.tokens = 0;
    assert_eq!(may_send(&l(), &c, true, 1), Err(Refusal::FactoryDay));
    c.factory_tokens = 0;
    assert_eq!(may_send(&l(), &c, true, 1), Ok(()));
}

#[test]
fn tokens_are_checked_not_conversations_for_an_open_chat() {
    let c = Count {
        address_conversations: u32::MAX,
        factory_conversations: u32::MAX,
        ..Count::default()
    };
    assert_eq!(may_send(&l(), &c, false, 1), Ok(()));
}

#[test]
fn filing_stops_at_two_for_an_address() {
    let under = Count {
        address_filed: ADDRESS_FILED - 1,
        ..Count::default()
    };
    let at = Count {
        address_filed: ADDRESS_FILED,
        ..Count::default()
    };
    assert_eq!(may_file(&l(), &under), Ok(()));
    assert_eq!(may_file(&l(), &at), Err(Refusal::AddressConversations));
}

#[test]
fn filing_stops_at_the_factory_s_day() {
    let under = Count {
        factory_filed: l().filed_per_day - 1,
        ..Count::default()
    };
    let at = Count {
        factory_filed: l().filed_per_day,
        ..Count::default()
    };
    assert_eq!(may_file(&l(), &under), Ok(()));
    assert_eq!(may_file(&l(), &at), Err(Refusal::FactoryDay));
}

const EVERY: [Refusal; 9] = [
    Refusal::Closed,
    Refusal::ReadOnly,
    Refusal::TooLong,
    Refusal::AddressRate,
    Refusal::AddressConversations,
    Refusal::ConversationFull,
    Refusal::FactoryDay,
    Refusal::Busy,
    Refusal::Rest,
];

#[test]
fn every_refusal_has_words() {
    let mut words = std::collections::BTreeSet::new();
    for r in EVERY {
        assert!(words.insert(r.word()), "{r:?}");
        assert!(r.text().ends_with('.'), "{r:?}");
    }
}

#[test]
fn the_texts_are_the_spec_s() {
    let spec = [
        "The concierge is not available for this project right now.",
        "This chat has ended. Start a new one to continue.",
        "That message is too long. Please keep it under 1,000 characters.",
        "That is a lot of messages. Please wait a few minutes.",
        "You have started several chats today. Please come back tomorrow.",
        "This chat has reached its length. Start a new one to continue.",
        "The concierge has answered all it can today. Please come back tomorrow.",
        "The concierge is busy. Please try again in a minute.",
        "I cannot answer just now. Please try again in a few minutes.",
    ];
    for (r, text) in EVERY.iter().zip(spec) {
        assert_eq!(r.text(), text);
    }
}

#[test]
fn the_constants_are_the_spec_s() {
    assert_eq!(limits::ADDRESS_WINDOW_SECS, 600);
    assert_eq!(limits::WAITS_PER_ADDRESS, 4);
    assert_eq!(limits::WAITS_PER_FACTORY, 8);
    assert_eq!(limits::CALLS_AT_ONCE, 2);
    assert_eq!(limits::TURNS_WAITING, 8);
    assert_eq!(limits::TOOL_ROUNDS, 3);
    assert_eq!(limits::TOOLS_PER_ROUND, 3);
    assert_eq!(limits::REPLY_CHARS, 2000);
    assert_eq!(limits::USAGE_MISSING, 4000);
}

#[test]
fn a_read_waits_only_with_room_at_both_bounds() {
    let (a, f) = (limits::WAITS_PER_ADDRESS, limits::WAITS_PER_FACTORY);
    assert!(limits::may_wait(0, 0));
    assert!(limits::may_wait(a - 1, f - 1));
    assert!(!limits::may_wait(a, 0));
    assert!(!limits::may_wait(0, f));
    assert!(!limits::may_wait(a, f));
}

#[test]
fn what_can_wait_is_far_below_the_connections() {
    // Every wait belongs to a turn, and a turn needs a seat, so this is all
    // that can be held, whatever the number of factories.
    let seats = limits::CALLS_AT_ONCE + limits::TURNS_WAITING;
    assert!(seats * 10 <= concierge::web::CONNECTIONS);
}
