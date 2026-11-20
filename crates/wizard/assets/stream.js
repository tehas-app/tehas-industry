// Reads a stream that the ticket wizard's page follows with `fetch` rather
// than EventSource, because a framed page sends its session as a header,
// and EventSource sends none. The workshop's pages follow theirs with the
// kit's stream; this goes when the wizard moves to the kit.

export const Stream = (() => {
  // Reads `body` and hands each record to `each`. Records end with `sep`:
  // "\n\n" for an event stream, "\n" for lines of JSON. `live` says whether
  // the page still follows this stream. What `each` returns, when it is
  // anything, stops the read and is the answer. Otherwise the answer is
  // "ended" when the stream ends or breaks, and "stop" when the page no
  // longer follows it.
  async function read(body, sep, live, each) {
    const reader = body.getReader();
    const dec = new TextDecoder();
    let buf = "";
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return live() ? "ended" : "stop";
        buf += dec.decode(value, { stream: true });
        let end;
        while ((end = buf.indexOf(sep)) >= 0) {
          const record = buf.slice(0, end);
          buf = buf.slice(end + sep.length);
          const stop = live() ? each(record) : "stop";
          if (stop) {
            reader.cancel().catch(() => {});
            return stop;
          }
        }
      }
    } catch (_) {
      return live() ? "ended" : "stop";
    }
  }

  // One event of an event stream: its name and its data lines joined.
  function event(record) {
    const lines = record.split("\n");
    const name = (lines.find((l) => l.startsWith("event: ")) || "").slice(7);
    const data = lines.filter((l) => l.startsWith("data: ")).map((l) => l.slice(6)).join("");
    return { name, data };
  }

  return { read, event };
})();
