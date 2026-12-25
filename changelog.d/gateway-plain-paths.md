### Changes

- The gateway answers 400 to a path after `/v1/` that, with its escapes decoded once, holds a double slash, an empty, `.` or `..` part, a backslash, a control character, a percent sign or bytes that are not UTF-8. A model's name with an escaped slash inside (`org%2Fname`) goes on. One that begins or ends with an escaped slash, has two together, or holds an escaped percent sign is refused. A tool whose base URL ends in a slash may send a double slash: take that last slash off.

### Adopter action

- For a person whose own tool calls the gateway with a key of theirs (`industry developer key`): before the update of industry, look at the base URL in the tool's settings, and where it ends in a slash (`http://gateway.<suffix>/<pool>/v1/`), take that slash off. Factories, the millwright and the workshop need nothing. To see that it worked, run this line by itself in bash or zsh after the update, with the base URL as it stands in the tool: `(read -rs KEY && printf 'Authorization: Bearer %s' "$KEY" | curl -sS -o /dev/null -w '%{http_code}\n' -H @- <base URL>/models)`. It waits and shows nothing: paste the key, then press Enter. It prints 200. Do not run `industry developer key` again for this, which would replace the key. A 400 means that the slash is still there. A 401 means that the key is not right.
