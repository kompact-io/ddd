import { expect, test } from "vitest";
import { render } from "./markdown.js";

test("Markdown: inline styles, safe links, no raw HTML, images not loaded", () => {
  expect(render("**b** *i* `c`")).toBe("<p><strong>b</strong> <em>i</em> <code>c</code></p>\n");
  expect(render("[x](https://e.org)")).toBe(
    '<p><a href="https://e.org" target="_blank" rel="noopener noreferrer">x</a></p>\n',
  );
  expect(render("<img src=x onerror=alert(1)>")).toBe("<p>&lt;img src=x onerror=alert(1)&gt;</p>\n");
  expect(render("[x](javascript:alert(1))")).not.toContain("<a");
  const img = render("![a cat](https://e.org/cat.png)");
  expect(img).not.toContain("<img");
  expect(img).toBe('<p><a href="https://e.org/cat.png" target="_blank" rel="noopener noreferrer">a cat</a></p>\n');
});
