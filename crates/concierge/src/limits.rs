//! What a visitor may do, as pure functions: no store, no clock and no
//! network in here. The checks of the gate, of a read-only chat and of a turn
//! already running come first and belong to the server (spec, "Limits").

use settings::Limits;

pub const MESSAGE_CHARS: usize = 1000;
pub const ADDRESS_WINDOW_SECS: i64 = 600;
pub const ADDRESS_WINDOW_MESSAGES: u32 = 10;
pub const ADDRESS_CONVERSATIONS: u32 = 5;
pub const ADDRESS_FILED: u32 = 2;
pub const CONVERSATION_TOKENS: u64 = 30_000;
pub const CALLS_AT_ONCE: usize = 2;
pub const TURNS_WAITING: usize = 8;
/// Reads waiting for a line, from one address and on one factory. Past these a
/// read answers at once and the page reads again in a moment, so a visitor
/// loses a little speed and no one loses a connection.
pub const WAITS_PER_ADDRESS: usize = 4;
pub const WAITS_PER_FACTORY: usize = 8;
pub const TOOL_ROUNDS: usize = 3;
pub const TOOLS_PER_ROUND: usize = 3;
pub const REPLY_CHARS: usize = 2000;
/// What an answer without a usage figure counts as: a count that cannot be
/// read is never zero.
pub const USAGE_MISSING: u64 = 4000;
/// All of a turn's reads, as JSON. Bytes and not characters: the model was
/// measured at up to one token for each byte. A whole `issue` in plain English
/// fits, and a second does not. A read that would pass it is cut to fit.
pub const TURN_RESULT_BYTES: usize = 12_000;
/// The least room a read is cut to. Less than this holds no words worth their
/// tokens.
pub const READ_MIN_BYTES: usize = 1_000;

/// What has been used, as the store counted it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub address_window: u32,
    pub address_conversations: u32,
    pub address_filed: u32,
    pub factory_conversations: u32,
    pub factory_tokens: u64,
    pub factory_filed: u32,
    pub messages: u32,
    pub tokens: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Closed,
    ReadOnly,
    TooLong,
    AddressRate,
    AddressConversations,
    ConversationFull,
    FactoryDay,
    Busy,
    Rest,
}

impl Refusal {
    pub fn word(self) -> &'static str {
        match self {
            Refusal::Closed => "closed",
            Refusal::ReadOnly => "read-only",
            Refusal::TooLong => "too-long",
            Refusal::AddressRate => "address-rate",
            Refusal::AddressConversations => "address-conversations",
            Refusal::ConversationFull => "conversation-full",
            Refusal::FactoryDay => "factory-day",
            Refusal::Busy => "busy",
            Refusal::Rest => "rest",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Refusal::Closed => "The concierge is not available for this project right now.",
            Refusal::ReadOnly => "This chat has ended. Start a new one to continue.",
            Refusal::TooLong => "That message is too long. Please keep it under 1,000 characters.",
            Refusal::AddressRate => "That is a lot of messages. Please wait a few minutes.",
            Refusal::AddressConversations => {
                "You have started several chats today. Please come back tomorrow."
            }
            Refusal::ConversationFull => {
                "This chat has reached its length. Start a new one to continue."
            }
            Refusal::FactoryDay => {
                "The concierge has answered all it can today. Please come back tomorrow."
            }
            Refusal::Busy => "The concierge is busy. Please try again in a minute.",
            Refusal::Rest => "I cannot answer just now. Please try again in a few minutes.",
        }
    }
}

/// Whether a message of `chars` characters may be taken; `new` when it opens
/// a conversation. The first refusal wins.
pub fn may_send(l: &Limits, c: &Count, new: bool, chars: usize) -> Result<(), Refusal> {
    if chars > MESSAGE_CHARS {
        return Err(Refusal::TooLong);
    }
    if c.address_window >= ADDRESS_WINDOW_MESSAGES {
        return Err(Refusal::AddressRate);
    }
    if new && c.address_conversations >= ADDRESS_CONVERSATIONS {
        return Err(Refusal::AddressConversations);
    }
    if new && c.factory_conversations >= l.conversations_per_day {
        return Err(Refusal::FactoryDay);
    }
    if c.messages >= l.messages_per_conversation || c.tokens >= CONVERSATION_TOKENS {
        return Err(Refusal::ConversationFull);
    }
    if c.factory_tokens >= l.tokens_per_day {
        return Err(Refusal::FactoryDay);
    }
    Ok(())
}

/// Whether a turn already taken may make one more model call. Only tokens
/// grow during a turn, so they are all there is to read here.
pub fn may_call(l: &Limits, c: &Count) -> Result<(), Refusal> {
    if c.tokens >= CONVERSATION_TOKENS {
        return Err(Refusal::ConversationFull);
    }
    if c.factory_tokens >= l.tokens_per_day {
        return Err(Refusal::FactoryDay);
    }
    Ok(())
}

/// Whether one more issue may be filed. The spec has no words of its own for
/// this, so it borrows two that say "tomorrow". An address at its limit has
/// started several chats, as a chat files at most once.
pub fn may_file(l: &Limits, c: &Count) -> Result<(), Refusal> {
    // A press GitHub refuses gives its claim back, so only this rate holds a
    // visitor who keeps pressing, each press spending anonymous allowance.
    if c.address_window >= ADDRESS_WINDOW_MESSAGES {
        return Err(Refusal::AddressRate);
    }
    if c.address_filed >= ADDRESS_FILED {
        return Err(Refusal::AddressConversations);
    }
    if c.factory_filed >= l.filed_per_day {
        return Err(Refusal::FactoryDay);
    }
    Ok(())
}

/// Whether one more read may wait, with `address` and `factory` waiting now.
pub fn may_wait(address: usize, factory: usize) -> bool {
    address < WAITS_PER_ADDRESS && factory < WAITS_PER_FACTORY
}
