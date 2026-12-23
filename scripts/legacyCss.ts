import postcss, { type Declaration, type Plugin, type Root } from 'postcss';

/**
 * Compatibility stylesheet for old Android WebViews (Chromium 66 on the
 * Android 9 TV emulator / factory images).
 *
 * Chromium 66 parses clamp()/min()/max() as generic CSS functions: a later
 * declaration overrides the earlier valid one and only fails at computed-value
 * time (resetting the property to `unset`). Prepending a fallback declaration
 * therefore does not work — the whole stylesheet has to be run again without
 * the unsupported syntax.
 *
 * This plugin keeps the modern CSS untouched and appends a complete, resolved
 * copy of it inside `@supports not (width: min(1px, 2px))`. Modern WebViews
 * skip that block; Chromium 66 applies it after the original rules, preserving
 * source order and specificity. In the copy:
 *
 *  - `clamp(min, preferred, max)` becomes its preferred (fluid) value, which
 *    keeps the logical-viewport scaling driven by --bp-vw/--bp-vh.
 *  - `min(a, b)` picks the best fixed/fluid argument, `max(a, b)` the first.
 *  - `env(x, fallback)` becomes the fallback (or 0px), `svh/dvh` become `vh`.
 *  - `inset` is expanded into top/right/bottom/left.
 *  - `:focus-visible/:has/:is/:where` selector parts are dropped so the
 *    [data-spatial-focus] half of a shared rule still applies.
 */

const MODERN_SELECTOR = /:(focus-visible|has|is|where)\b/i;
const MODERN_VALUE = /(?:^|[^a-zA-Z0-9_-])(?:clamp|min|max|env)\(|(?:svh|dvh|lvh)\b/i;

function splitTopLevel(input: string, separator: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let quote = '';
  let start = 0;
  for (let i = 0; i < input.length; i += 1) {
    const ch = input[i];
    if (quote) {
      if (ch === '\\') i += 1;
      else if (ch === quote) quote = '';
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (ch === '(' || ch === '[') {
      depth += 1;
      continue;
    }
    if (ch === ')' || ch === ']') {
      depth = Math.max(0, depth - 1);
      continue;
    }
    if (ch === separator && depth === 0) {
      parts.push(input.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(input.slice(start));
  return parts;
}

function splitWhitespace(input: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let quote = '';
  let start = -1;
  for (let i = 0; i < input.length; i += 1) {
    const ch = input[i];
    if (quote) {
      if (ch === '\\') i += 1;
      else if (ch === quote) quote = '';
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      if (start === -1) start = i;
      continue;
    }
    if (ch === '(' || ch === '[') depth += 1;
    else if (ch === ')' || ch === ']') depth = Math.max(0, depth - 1);
    if (/\s/.test(ch) && depth === 0) {
      if (start !== -1) {
        parts.push(input.slice(start, i));
        start = -1;
      }
      continue;
    }
    if (start === -1) start = i;
  }
  if (start !== -1) parts.push(input.slice(start));
  return parts;
}

function findClosingParen(input: string, openIndex: number): number {
  let depth = 0;
  let quote = '';
  for (let i = openIndex; i < input.length; i += 1) {
    const ch = input[i];
    if (quote) {
      if (ch === '\\') i += 1;
      else if (ch === quote) quote = '';
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (ch === '(') depth += 1;
    else if (ch === ')') {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

type FunctionHandler = (name: string, inner: string, recurse: (value: string) => string) => string | null;

function transformFunctions(value: string, handler: FunctionHandler): string {
  const recurse = (chunk: string) => transformFunctions(chunk, handler);
  let out = '';
  let i = 0;
  while (i < value.length) {
    const ch = value[i];
    if (ch === '"' || ch === "'") {
      const quote = ch;
      let j = i + 1;
      while (j < value.length) {
        if (value[j] === '\\') j += 2;
        else if (value[j] === quote) {
          j += 1;
          break;
        } else j += 1;
      }
      out += value.slice(i, j);
      i = j;
      continue;
    }
    if (/[a-zA-Z_-]/.test(ch)) {
      let j = i + 1;
      while (j < value.length && /[a-zA-Z0-9_-]/.test(value[j])) j += 1;
      const name = value.slice(i, j);
      if (value[j] === '(') {
        const close = findClosingParen(value, j);
        if (close !== -1) {
          const lower = name.toLowerCase();
          if (lower === 'url') {
            out += value.slice(i, close + 1);
            i = close + 1;
            continue;
          }
          const inner = value.slice(j + 1, close);
          const replacement = handler(lower, inner, recurse);
          if (replacement !== null) {
            out += replacement;
            i = close + 1;
            continue;
          }
          out += `${name}(${recurse(inner)})`;
          i = close + 1;
          continue;
        }
      }
      out += name;
      i = j;
      continue;
    }
    out += ch;
    i += 1;
  }
  return out;
}

function pickMinArgument(args: string[], prop: string): string {
  const vertical = /^(max-|min-)?height$/i.test(prop);
  if (vertical) {
    const vh = args.find((arg) => /\d(?:svh|dvh|lvh|vh)\b/i.test(arg));
    if (vh) return vh;
  }
  const fixed = args
    .map((arg) => {
      const match = /^(-?\d*\.?\d+)px$/i.exec(arg);
      return match ? { arg, size: Number(match[1]) } : null;
    })
    .filter((entry): entry is { arg: string; size: number } => !!entry && entry.size > 0 && entry.size <= 800)
    .sort((a, b) => a.size - b.size);
  if (fixed.length) return fixed[0].arg;
  const fluid = args.find((arg) => /(%|vw|vh|vmin|vmax|var\(--bp-|calc\()/i.test(arg));
  if (fluid) return fluid;
  return args[0];
}

function needsCalcWrapping(expression: string): boolean {
  let depth = 0;
  let quote = '';
  for (let i = 0; i < expression.length; i += 1) {
    const ch = expression[i];
    if (quote) {
      if (ch === '\\') i += 1;
      else if (ch === quote) quote = '';
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (ch === '(' || ch === '[') {
      depth += 1;
      continue;
    }
    if (ch === ')' || ch === ']') {
      depth = Math.max(0, depth - 1);
      continue;
    }
    if (depth !== 0) continue;
    if (ch === '*' || ch === '/') return true;
    // CSS calc requires whitespace around binary + and -; identifiers such as
    // var(--bp-vh, 100vh) are inside parens and never reach this branch.
    if ((ch === '+' || ch === '-') && /\s/.test(expression[i - 1] ?? '') && /\s/.test(expression[i + 1] ?? '')) {
      return true;
    }
  }
  return false;
}

/**
 * The CSS pipeline lowers `min(calc(var(--bp-vw) * .93), 1900px)` to
 * `min(var(--bp-vw) * .93, 1900px)` (valid inside a math function). When a
 * single argument is lifted out of clamp()/min()/max() it needs calc() again.
 */
function asMathComponent(expression: string): string {
  const trimmed = expression.trim();
  return needsCalcWrapping(trimmed) ? `calc(${trimmed})` : trimmed;
}

function legacyValue(value: string, prop: string): string {
  const simplified = transformFunctions(value, (name, inner, recurse) => {
    if (name === 'clamp') {
      const args = splitTopLevel(inner, ',');
      if (args.length === 3) return asMathComponent(recurse(args[1].trim()));
      return null;
    }
    if (name === 'min') {
      const args = splitTopLevel(inner, ',')
        .map((part) => part.trim())
        .filter(Boolean);
      if (!args.length) return null;
      return asMathComponent(recurse(pickMinArgument(args, prop)));
    }
    if (name === 'max') {
      const args = splitTopLevel(inner, ',')
        .map((part) => part.trim())
        .filter(Boolean);
      if (!args.length) return null;
      return asMathComponent(recurse(args[0]));
    }
    if (name === 'env') {
      const args = splitTopLevel(inner, ',');
      if (args.length > 1) return asMathComponent(recurse(args.slice(1).join(',').trim()));
      return '0px';
    }
    return null;
  });
  return simplified
    .replace(/(\d*\.?\d+)(?:svh|dvh|lvh)\b/gi, '$1vh')
    .replace(/\s+/g, ' ')
    .trim();
}

function expandInset(decl: Declaration): void {
  const parts = splitWhitespace(decl.value);
  let top: string;
  let right: string;
  let bottom: string;
  let left: string;
  if (parts.length === 1) {
    top = right = bottom = left = parts[0];
  } else if (parts.length === 2) {
    top = bottom = parts[0];
    right = left = parts[1];
  } else if (parts.length === 3) {
    top = parts[0];
    right = left = parts[1];
    bottom = parts[2];
  } else if (parts.length === 4) {
    [top, right, bottom, left] = parts;
  } else {
    return;
  }
  for (const [prop, value] of [
    ['top', top],
    ['right', right],
    ['bottom', bottom],
    ['left', left],
  ] as const) {
    decl.cloneBefore({ prop, value });
  }
  decl.remove();
}

function buildLegacyCopy(root: Root): Root {
  const legacy = root.clone();

  // Keyframes only animate standard properties once parsed; the original
  // @keyframes rules already work in Chromium 66, so do not duplicate them.
  legacy.walkAtRules((atRule) => {
    if (/keyframes$/i.test(atRule.name)) atRule.remove();
  });

  legacy.walkRules((rule) => {
    const safe = splitTopLevel(rule.selector, ',')
      .map((part) => part.trim())
      .filter((selector) => selector && !MODERN_SELECTOR.test(selector));
    if (!safe.length) {
      rule.remove();
      return;
    }
    rule.selector = safe.join(',\n');
  });

  legacy.walkDecls((decl) => {
    if (decl.prop === 'inset') {
      expandInset(decl);
      return;
    }
    if (!MODERN_VALUE.test(decl.value)) return;
    const fallback = legacyValue(decl.value, decl.prop);
    if (fallback) decl.value = fallback;
  });

  return legacy;
}

export function legacyCssPlugin(): Plugin {
  return {
    postcssPlugin: 'vesper-legacy-css',
    Once(root) {
      // The extra copy is only needed when min() is missing; modern browsers
      // skip the guard. Emit it once per processed stylesheet.
      if (root.nodes.some((node) => node.type === 'atrule' && node.name === 'supports' && node.params.includes('min(1px, 2px)'))) {
        return;
      }
      const legacy = buildLegacyCopy(root);
      if (!legacy.nodes || !legacy.nodes.length) return;
      const guard = postcss.atRule({ name: 'supports', params: 'not (width: min(1px, 2px))' });
      guard.append(legacy.nodes);
      root.append(guard);
    },
  };
}
