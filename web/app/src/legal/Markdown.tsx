import { Fragment, type ReactNode } from 'react';
import { Link } from 'react-router';
import styles from './legal.module.css';

/**
 * A small, safe Markdown subset for the legal drafts: `#`, `##`, `###` headings, `>` notes,
 * `-` lists, paragraphs, **bold**, `code`, [links](href) and [TO FILL: ...] placeholders.
 * Everything becomes React elements; nothing is injected as HTML. Only relative, https and
 * mailto links are kept as links.
 */
export type Block =
  | { kind: 'h'; level: 1 | 2 | 3; text: string }
  | { kind: 'note'; text: string }
  | { kind: 'ul'; items: string[] }
  | { kind: 'p'; text: string };

export function parseBlocks(src: string): Block[] {
  const blocks: Block[] = [];
  let para: string[] = [];
  let list: string[] | null = null;
  const flush = () => {
    if (para.length) blocks.push({ kind: 'p', text: para.join(' ') });
    para = [];
    if (list) blocks.push({ kind: 'ul', items: list });
    list = null;
  };
  for (const raw of src.replace(/\r\n/g, '\n').split('\n')) {
    const line = raw.trimEnd();
    const h = /^(#{1,3})\s+(.+)$/.exec(line);
    if (!line.trim()) flush();
    else if (h) {
      flush();
      blocks.push({ kind: 'h', level: h[1].length as 1 | 2 | 3, text: h[2] });
    } else if (line.startsWith('> ')) {
      flush();
      blocks.push({ kind: 'note', text: line.slice(2) });
    } else if (/^-\s+/.test(line)) {
      if (para.length) {
        blocks.push({ kind: 'p', text: para.join(' ') });
        para = [];
      }
      (list ??= []).push(line.replace(/^-\s+/, ''));
    } else if (list && /^\s+\S/.test(raw)) {
      list[list.length - 1] += ` ${line.trim()}`;
    } else {
      if (list) flush();
      para.push(line.trim());
    }
  }
  flush();
  return blocks;
}

const TOKEN = /(\*\*[^*]+\*\*|`[^`]+`|\[TO FILL[^\]]*\]|\[[^\]]+\]\([^)\s]+\))/g;
const SAFE_HREF = /^(\/(?!\/)|https:\/\/|mailto:)/;

export function renderInline(text: string): ReactNode[] {
  return text.split(TOKEN).map((part, i) => {
    if (!part) return null;
    if (part.startsWith('**') && part.endsWith('**') && part.length > 4) {
      return <strong key={i}>{renderInline(part.slice(2, -2))}</strong>;
    }
    if (part.startsWith('`') && part.endsWith('`') && part.length > 2) return <code key={i}>{part.slice(1, -1)}</code>;
    if (part.startsWith('[TO FILL')) {
      return (
        <mark key={i} className={styles.fill}>
          {part}
        </mark>
      );
    }
    const link = /^\[([^\]]+)\]\(([^)\s]+)\)$/.exec(part);
    if (link) {
      const [, label, href] = link;
      if (!SAFE_HREF.test(href)) return <Fragment key={i}>{label}</Fragment>;
      return href.startsWith('/') ? (
        <Link key={i} to={href}>
          {label}
        </Link>
      ) : (
        <a key={i} href={href} rel="noopener noreferrer">
          {label}
        </a>
      );
    }
    return <Fragment key={i}>{part}</Fragment>;
  });
}

/** The page supplies its own h1, so a leading `#` heading in the document is skipped. */
export function Markdown({ source }: { source: string }) {
  const blocks = parseBlocks(source);
  return (
    <>
      {blocks.map((b, i) => {
        if (b.kind === 'h' && b.level === 1 && i === 0) return null;
        switch (b.kind) {
          case 'h':
            return b.level === 3 ? <h3 key={i}>{renderInline(b.text)}</h3> : <h2 key={i}>{renderInline(b.text)}</h2>;
          case 'note':
            return (
              <p key={i} role="note" className={styles.banner}>
                {renderInline(b.text)}
              </p>
            );
          case 'ul':
            return (
              <ul key={i}>
                {b.items.map((it, j) => (
                  <li key={j}>{renderInline(it)}</li>
                ))}
              </ul>
            );
          default:
            return <p key={i}>{renderInline(b.text)}</p>;
        }
      })}
    </>
  );
}
