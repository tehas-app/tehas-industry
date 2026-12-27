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
seconds unless `--wait` says, at most 3600): look in the chat before you send it
again. 4 means the message was delivered and gets no answer, as the chat's
server started again before it: the session does not take it up again by itself,
and may have done a part of it, so look in the chat first here too. 77 is a key the chat refused or a factory the sender is
not listed for. 78 is a missing `MW_CHAT_URL` or key file, and then nothing
was sent. 1 is another failure, and the words say which of two it is. "Not
delivered" is certain: send the message again once the cause is gone. "Not
known whether the message arrived": look in the chat before you send it again,
or the message may be there twice.

The command itself tries again while the chat cannot be reached, for 120
seconds unless `--retry` says, at most 600, so do not wrap it in a loop: each
run is a new message. All tries of one run have the same key, so the chat has
the message once. "Not known" is left when the connection broke, no answer came
in time or it did not read, a server failed on the way, or another server
answered with a page of its own, and no later try had an answer that says more.
To a chat of an older release, which reads no keys, it sends the message once.
That a message is in the chat does not say that the session acts on it: when
the chat's server starts again before the answer, the answer does not come, and
the message says so (exit 4).

A message from a sender reaches the session framed as a program's, never
the administrator's: it approves nothing and widens nothing. Act on it as
on any other session's word, so a hold it gives is recorded with
`mw-mem hold add` before it is honoured.
