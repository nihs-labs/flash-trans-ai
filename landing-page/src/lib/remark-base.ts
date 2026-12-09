// Remark plugin: prefixes root-absolute Markdown links/images with the site base.
import { withBase } from "./base";

interface MdNode {
  type: string;
  url?: string;
  children?: MdNode[];
}

export function remarkBaseLinks(opts: { base: string }) {
  const walk = (n: MdNode): void => {
    if ((n.type === "link" || n.type === "image" || n.type === "definition") && n.url) {
      n.url = withBase(n.url, opts.base);
    }
    n.children?.forEach(walk);
  };
  return (tree: MdNode): void => walk(tree);
}
