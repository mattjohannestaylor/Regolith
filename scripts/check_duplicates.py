#!/usr/bin/env python3
"""Find duplicate `fn` names inside one `impl` block, and duplicate module-level items per file (and per inline module).

Does not call cargo or rustc (AGENTS.md D54). A rough tokenizer: it removes comments, strings and char literals, then
follows braces. `#[cfg(...)]`-gated alternatives are legal and are skipped, as are `#[test]`-less trait declarations.

usage: python3 scripts/check_duplicates.py [paths...]     (default: crates/)
exit status 1 when a duplicate is found.
       python3 scripts/check_duplicates.py --impl-across TYPE FILE    (the same method in two `impl TYPE` blocks)
"""
import os, re, sys

def strip(src):
    out = []; i = 0; n = len(src)
    while i < n:
        c = src[i]; d = src[i:i+2]
        if d == '//':
            while i < n and src[i] != '\n': i += 1
        elif d == '/*':
            depth = 1; i += 2
            while i < n and depth:
                if src[i:i+2] == '/*': depth += 1; i += 2
                elif src[i:i+2] == '*/': depth -= 1; i += 2
                else:
                    if src[i] == '\n': out.append('\n')
                    i += 1
        elif c == 'r' and re.match(r'r#*"', src[i:i+8]) and (i == 0 or not (src[i-1].isalnum() or src[i-1] == '_')):
            m = re.match(r'r(#*)"', src[i:]); hashes = m.group(1); i += len(m.group(0))
            end = '"' + hashes
            j = src.find(end, i); j = n if j < 0 else j
            out.append('""' + '\n' * src[i:j].count('\n')); i = j + len(end)
        elif c == '"':
            i += 1; nl = 0
            while i < n and src[i] != '"':
                if src[i] == '\\': i += 1
                if i < n and src[i] == '\n': nl += 1
                i += 1
            i += 1; out.append('""' + '\n' * nl)
        elif c == "'":
            m = re.match(r"'(\\.[^']*|[^\\'])'", src[i:i+12])
            if m: out.append("' '"); i += len(m.group(0))
            else: out.append(c); i += 1
        else:
            out.append(c); i += 1
    return ''.join(out)

ITEM = re.compile(r'^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+|unsafe\s+|async\s+|extern\s+"[^"]*"\s+)*(fn|struct|enum|trait|type|static|const|union)\s+([A-Za-z_][A-Za-z0-9_]*)')
IMPL = re.compile(r'^\s*(?:unsafe\s+)?impl\b')
MOD = re.compile(r'^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{')

def scan(path):
    problems = []
    with open(path, encoding='utf-8') as handle:
        src = strip(handle.read())
    lines = src.split('\n')
    # scope stack entries: (kind, name, depth_inside, {name: line})
    stack = [('file', '', 0, {})]
    depth = 0
    cfg_pending = False
    pending = None   # kind awaiting its '{'
    for ln, line in enumerate(lines, 1):
        s = line.strip()
        if s.startswith('#[') or s.startswith('#!['):
            if re.match(r'#!?\[cfg(_attr)?\(', s): cfg_pending = True
            # attributes can share a line with the item; fall through only if text follows ']'
            rest = s[s.rfind(']') + 1:].strip() if ']' in s else ''
            if not rest: continue
            line = rest
        top = stack[-1]
        kind_here = None
        if depth == top[2]:
            if IMPL.match(line) and '{' in line:
                kind_here = ('impl', line.strip()[:60])
            elif MOD.match(line):
                kind_here = ('mod', MOD.match(line).group(1))
            else:
                m = ITEM.match(line)
                if m and top[0] in ('file', 'mod', 'impl'):
                    kind, name = m.group(1), m.group(2)
                    # in an impl, only fn / const / type count; at module level any item (types and values differ)
                    ns = {'fn': 'v', 'const': 'v', 'static': 'v', 'struct': 't', 'enum': 't', 'trait': 't', 'type': 't', 'union': 't'}[kind]
                    key = (ns, name)
                    if top[0] == 'impl' and kind not in ('fn', 'const', 'type'):
                        pass
                    elif cfg_pending:
                        pass
                    elif kind == 'const' and name == '_':
                        # `const _: () = assert!(...)` is legal any number of times; the name is deliberately
                        # not an identifier, so it is not a duplicate (found 2026-12-03 on three real files).
                        pass
                    elif key in top[3]:
                        where = 'impl block' if top[0] == 'impl' else 'module'
                        problems.append(f'{path}:{ln}: duplicate {kind} `{name}` in {where} {top[1]!r} (first at line {top[3][key]})')
                    else:
                        top[3][key] = ln
                    if '{' not in line and top[0] != 'impl' and kind in ('struct',) : pass
        if line.strip() and not line.strip().startswith('#'):
            if not (depth == top[2] and ITEM.match(line) is None and IMPL.match(line) is None and MOD.match(line) is None and line.strip().startswith(('.', ')', '}', ']')) ):
                pass
            # an item or statement line resets the cfg flag once it has been consumed
            if depth == top[2] and (ITEM.match(line) or IMPL.match(line) or MOD.match(line) or line.strip().startswith(('use ', 'pub use ', 'macro_rules'))):
                cfg_pending = False
        for ch in line:
            if ch == '{':
                depth += 1
                if kind_here is not None:
                    stack.append((kind_here[0], kind_here[1], depth, {}))
                    kind_here = None
            elif ch == '}':
                if stack[-1][2] == depth and len(stack) > 1: stack.pop()
                depth -= 1
    return problems

def across_impls(path, type_name):
    """The same method name in two inherent `impl TYPE { }` blocks of one file (rustc: duplicate definitions)."""
    problems = []
    with open(path, encoding='utf-8') as handle:
        src = strip(handle.read())
    head = re.compile(r'^\s*impl(?:<[^>]*>)?\s+' + re.escape(type_name) + r'\s*\{')
    seen = {}; depth = 0; inside = None
    for ln, line in enumerate(src.split('\n'), 1):
        if inside is None and head.match(line):
            inside = depth + 1
        elif inside is not None and depth == inside:
            m = re.match(r'^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+|unsafe\s+|async\s+)*fn\s+([A-Za-z_][A-Za-z0-9_]*)', line)
            if m:
                name = m.group(1)
                if name in seen: problems.append(f'{path}:{ln}: `{name}` is defined in two `impl {type_name}` blocks (first at line {seen[name]})')
                else: seen[name] = ln
        for ch in line:
            if ch == '{': depth += 1
            elif ch == '}':
                if inside is not None and depth == inside: inside = None
                depth -= 1
    return problems

def main(argv):
    if len(argv) >= 4 and argv[1] == '--impl-across':
        probs = across_impls(argv[3], argv[2])
        for p in probs: print(p)
        print(f'{len(probs)} cross-block duplicates of impl {argv[2]}')
        return 1 if probs else 0
    roots = argv[1:] or ['crates']
    files = []
    for r in roots:
        if os.path.isfile(r): files.append(r); continue
        for d, dirs, fs in os.walk(r):
            dirs[:] = [x for x in dirs if x not in ('target', '.git', '__pycache__')]
            files += [os.path.join(d, f) for f in fs if f.endswith('.rs')]
    problems = []
    for f in sorted(files): problems += scan(f)
    for p in problems: print(p)
    print(f'{len(files)} files scanned, {len(problems)} duplicates')
    return 1 if problems else 0

if __name__ == '__main__':
    sys.exit(main(sys.argv))
