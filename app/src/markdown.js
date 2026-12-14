// Chat text is Markdown. markdown-it with raw HTML off escapes any HTML in
// the text and refuses `javascript:` and similar links, so its output is
// safe for `v-html` without a sanitiser. Links open in a new tab; images
// aren't loaded: they are shown as a link, their alt text as its text.
import MarkdownIt from "markdown-it";

const md = new MarkdownIt({ html: false, linkify: true, breaks: true });

md.renderer.rules.link_open = (tokens, i, options, env, self) => {
  tokens[i].attrSet("target", "_blank");
  tokens[i].attrSet("rel", "noopener noreferrer");
  return self.renderToken(tokens, i, options);
};

md.renderer.rules.image = (tokens, i, options, env, self) => {
  const t = tokens[i];
  const alt = self.renderInlineAsText(t.children, options, env) || "image";
  const src = t.attrGet("src"); // "" if markdown-it refused it
  if (!src) return md.utils.escapeHtml(alt);
  return `<a href="${md.utils.escapeHtml(src)}" target="_blank" rel="noopener noreferrer">${md.utils.escapeHtml(alt)}</a>`;
};

/** Chat text (Markdown) as HTML. */
export const render = (text) => md.render(text);

function tokenText(token) {
  if (token.children) return token.children.map(tokenText).join("");
  if (["text", "code_inline", "code_block", "fence"].includes(token.type)) return token.content;
  if (token.type === "hardbreak" || token.type === "softbreak") return " ";
  return "";
}

/** A single-line plain-text summary for interpolation, never HTML output. */
export function textPreview(markdown) {
  const text = md.parse(markdown, {}).map(tokenText).join(" ").replace(/\s+/g, " ").trim();
  const chars = Array.from(text);
  return chars.length <= 100 ? text : `${chars.slice(0, 99).join("")}…`;
}
