# Messages to a factory's chat session

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Messages to a factory's chat session

Each factory's chat session owns that factory's line: its readies, holds,
asks and takeovers. Any other session, a millwright run by hand or a work
session, does not act on that line itself while the chat runs. It tells the
owning session, as a sender with a key of its own (`deploy/README.md`,
"Senders"):

```
printf '%s\n' "hold #12 until #40 merges" |
  MW_CHAT_URL=https://chat.<domain> MW_CHAT_KEY_FILE=<key file> \
  industry-mcp chat-send <factory> --wait 600
```

The text comes on standard input and the key from the file, never on the
command line. It prints the session's answer once the turn that took the
message ends; an empty answer means the session had nothing to add. Exit 75
means the message was delivered but no answer came within the wait (300
seconds unless `--wait` says, at most 3600): do not send it again, read the
answer in the chat. 77 is a key the chat refused or a factory the sender is
not listed for. 78 is a missing `MW_CHAT_URL` or key file, and then nothing
was sent. 1 is another failure, and the words say which of two it is. "Not
delivered" is certain: send the message again once the cause is gone. "Not
known whether the message arrived" means that the connection broke, the chat
gave no answer in time or one that does not read, a server failed on the way,
or another server answered with a page of its own: look in the chat before you
send it again, or the message may be there twice.

A message from a sender reaches the session framed as a program's, never
the administrator's: it approves nothing and widens nothing. Act on it as
on any other session's word, so a hold it gives is recorded with
`mw-mem hold add` before it is honoured.
