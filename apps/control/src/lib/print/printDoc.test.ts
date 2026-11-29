import { describe, expect, it } from "vitest";
import type { OrderOfService } from "$protocol";
import { escapeHtml, orderHtml, slidesHtml } from "./printDoc";

const order: OrderOfService = {
  playlist: "00000000-0000-4000-8000-000000000001",
  title: "Synthetic <Service>",
  items: [
    { kind: "header", title: "Gathering" },
    {
      kind: "presentation",
      title: "Song of Testing",
      ccli: "Song of Testing\nCCLI Song # 1234567",
      lyrics: [{ name: "Verse 1", text: "Line one\nLine & two" }, { text: "Unnamed words" }],
      notes: "Slow start",
    },
    { kind: "media", title: "Countdown video" },
    { kind: "header", title: "Word" },
    { kind: "placeholder", title: "Special song TBD" },
  ],
  license: "CCLI Licence # 987654",
};

describe("print pages", () => {
  it("escapes every text", () => {
    expect(escapeHtml(`<a href="x">'&'</a>`)).toBe("&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;");
  });

  it("prints an order of service with headers as headings and the other items numbered", () => {
    const html = orderHtml(order);
    expect(html).toContain("<h1>Synthetic &lt;Service&gt;</h1>");
    expect(html).toContain("<h2>Gathering</h2>");
    expect(html).toContain('<span class="n">1.</span> Song of Testing');
    expect(html).toContain('<span class="n">2.</span> Countdown video');
    // Numbering carries on past a header.
    expect(html).toContain('<span class="n">3.</span> Special song TBD');
    expect(html).toContain('<p class="ccli">Song of Testing<br>CCLI Song # 1234567</p>');
    expect(html).toContain("<h4>Verse 1</h4><p>Line one<br>Line &amp; two</p>");
    expect(html).toContain('<div class="section"><p>Unnamed words</p></div>');
    expect(html).toContain('<p class="notes">Notes: Slow start</p>');
    expect(html).toContain('<p class="license">CCLI Licence # 987654</p>');
  });

  it("puts slides on sheets of the chosen size, the title on the first", () => {
    const urls = Array.from({ length: 5 }, (_, i) => `http://box:5555/s/${i}?a=1&b=2`);
    const html = slidesHtml("Deck", urls, 2);
    expect(html.match(/<section class="sheet per-2">/g)).toHaveLength(3);
    expect(html.match(/<h1>/g)).toHaveLength(1);
    expect(html).toContain('src="http://box:5555/s/0?a=1&amp;b=2"');
    expect(html).toContain('alt="Slide 5"');
    expect(slidesHtml("Deck", urls, 6).match(/<section/g)).toHaveLength(1);
  });
});
