// SPEC-057: đọc XML tối giản (phần tử, thuộc tính, văn bản) cho manifest MSIX và báo cáo WACK — không phụ thuộc gói ngoài.
// Không hỗ trợ DTD / entity ngoài (không cần, và cũng không được phép với dữ liệu lạ).

const ENT = { "&lt;": "<", "&gt;": ">", "&amp;": "&", "&quot;": '"', "&apos;": "'" };
const unescapeXml = (s) => s.replace(/&(lt|gt|amp|quot|apos);/g, (m) => ENT[m]);
export const escapeXml = (s) =>
  String(s).replace(
    /[<>&"']/g,
    (c) => ({ "<": "&lt;", ">": "&gt;", "&": "&amp;", '"': "&quot;", "'": "&apos;" })[c],
  );

/** → { name, attrs, children, text } của phần tử gốc. Ném lỗi khi thẻ không khớp. */
export function parseXml(xml) {
  const src = xml
    .replace(/^\uFEFF/, "")
    .replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, (_, c) => escapeXml(c))
    .replace(/<\?[\s\S]*?\?>/g, "")
    .replace(/<!--[\s\S]*?-->/g, "");
  const re = /<(\/?)([A-Za-z_][\w:.-]*)((?:\s+[\w:.-]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>|([^<]+)/g;
  const root = { name: "#root", attrs: {}, children: [], text: "" };
  const stack = [root];
  let m;
  while ((m = re.exec(src))) {
    const top = stack[stack.length - 1];
    if (m[5] !== undefined) {
      top.text += unescapeXml(m[5]);
      continue;
    }
    const [, close, name, rawAttrs, selfClose] = m;
    if (close) {
      if (top.name !== name) throw new Error(`XML không hợp lệ: </${name}> không khớp <${top.name}>`);
      stack.pop();
      continue;
    }
    const attrs = {};
    for (const a of rawAttrs.matchAll(/([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g))
      attrs[a[1]] = unescapeXml(a[2] ?? a[3]);
    const el = { name, attrs, children: [], text: "" };
    top.children.push(el);
    if (!selfClose) stack.push(el);
  }
  if (stack.length !== 1)
    throw new Error(`XML không hợp lệ: thiếu thẻ đóng </${stack[stack.length - 1].name}>`);
  if (root.children.length !== 1) throw new Error("XML không hợp lệ: cần đúng một phần tử gốc");
  return root.children[0];
}

/** Mọi phần tử con cháu có tên `name` (đúng tiền tố, vd `rescap:Capability`). */
export function findAll(el, name, out = []) {
  for (const c of el.children) {
    if (c.name === name) out.push(c);
    findAll(c, name, out);
  }
  return out;
}
