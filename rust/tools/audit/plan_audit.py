import re, pathlib, sys
U = pathlib.Path(sys.argv[1])
R = pathlib.Path(sys.argv[2])
core = R/'crates/audioid-core/src'
lines = (U/'00_COMMON.md').read_text(encoding='utf-8').splitlines()
c00 = '\n'.join(lines)
out = []
def P(s=''): out.append(s)

# --- locate tables by their header rows
def rows(lo, hi, ncols):
    res = []
    for i in range(lo, hi):
        m = re.match(r'^\|\s*`([a-z_]+\.[a-z_]+)`\s*\|(.*)\|\s*$', lines[i])
        if m:
            cells = [c.strip() for c in re.split(r'(?<!\\)\|', m.group(2))]
            res.append((m.group(1), cells))
    return res
# user table ends at the line before the 8.3a header; find headers
hdr = [i for i,l in enumerate(lines) if l.startswith('|---')]
P(f'table separators at lines: {[h+1 for h in hdr if h>330]}')
def at(prefix):
    # first line starting with `prefix` (the section headers move when 00_COMMON grows)
    return next(i for i, l in enumerate(lines) if l.startswith(prefix))
h83, h83a, h84, h85 = at('### 8.3 '), at('### 8.3a '), at('### 8.4 '), at('### 8.5 ')
user = rows(h83 - 20, h83a, 4)
internal = rows(h83a, h84, 3)
events = rows(h84, h85, 3)
P(f'user-facing command rows: {len(user)}; internal (8.3a): {len(internal)}; events: {len(events)}')

api = (core/'api/mod.rs').read_text(encoding='utf-8')
listed = set(re.findall(r'"([a-z_]+\.[a-z_]+)"', api.split('pub fn route')[0]))
code = '\n'.join(p.read_text(encoding='utf-8') for p in R.rglob('*.rs'))

P('\n== A. user-facing commands (owner column) vs Rust router')
need_rust, shell_only, orchestrated = [], [], []
for name, cells in user:
    owner = cells[0]
    if owner in ('R','K+R','K→R→K'): need_rust.append(name)
    elif owner == 'K→R': orchestrated.append(name)
    else: shell_only.append((name, owner))
P(f'  Rust-implemented (R, K+R, K→R→K): {len(need_rust)}')
for n in need_rust:
    P(f'    {"OK     " if n in listed else "MISSING"} {n}')
P(f'  K→R (shell orchestrates; Rust side is either the same name or an 8.3a command): {len(orchestrated)}')
internal_names = {n for n,_ in internal}
for n in orchestrated:
    if n in listed: P(f'    same-name Rust handler present: {n}')
    else:
        P(f'    {n}: handled by shell via internal commands (see below)')
P(f'  shell-only (K): {[n for n,_ in shell_only]}')

P('\n== B. internal commands 8.3a (Rust must implement ALL)')
for n,_ in internal:
    P(f'    {"OK     " if n in listed else "MISSING"} {n}')

P('\n== C. events 00 §8.4 emitted by Rust code')
emitted = set(re.findall(r'(?:reliable|latest|latest_throttled)\(\s*"([a-z_]+\.[a-z_]+)"', code))
emitted |= {'library.changed' if 'library_changed(' in code else '', 'collection.changed' if 'collection_changed(' in code else '', 'system.warning' if '.warning(' in code else ''}
for n,_ in events:
    kot = n in ('perm.changed','app.navigate')
    P(f'    {"OK     " if n in emitted else ("shell   " if kot else "MISSING")} {n}')

P('\n== D. SQLite DDL: 00 §7.2 vs 001_init.sql (whitespace/comments ignored)')
sql = (core/'db/migrations/001_init.sql').read_text(encoding='utf-8')
def stmts(t):
    t = re.sub(r'--[^\n]*', '', t)
    return [re.sub(r'\s+', '', s) for s in re.findall(r'CREATE (?:TABLE|INDEX)[^;]*;', t)]
a, b = stmts(c00), stmts(sql)
P(f'    statements: 00={len(a)} rs={len(b)}; identical sets: {sorted(a)==sorted(b)}')
for s in a:
    if s not in b:
        near = [x for x in b if x[:40]==s[:40]]
        P('    DIFF 00 : ' + s[:400])
        if near: P('    DIFF rs : ' + near[0][:400])

P('\n== E. settings (00 §7.4) vs registry')
sect = '\n'.join(lines[270:340])
keys00 = []
for m in re.finditer(r'`((?:listen|compile|notify|history|ui)\.[a-z_]+)`', sect):
    if m.group(1) not in keys00: keys00.append(m.group(1))
rs_set = (core/'settings.rs').read_text(encoding='utf-8')
reg = re.findall(r'\("((?:listen|compile|notify|history|ui)\.[a-z_]+)", Kind::(\w+)(?:\s*\{([^}]*)\}|\(([^)]*)\))?', rs_set)
regkeys = [k for k,_,_,_ in reg]
P(f'    00 keys {len(keys00)} / registry {len(regkeys)}; missing in registry: {[k for k in keys00 if k not in regkeys]}; extra: {[k for k in regkeys if k not in keys00]}')
for l in lines[270:340]:
    if re.search(r'`(?:listen|compile|notify|history|ui)\.', l): P('    00> ' + l[:200])
for k, kind, body, par in reg: P(f'    rs> {k}: {kind} {body or par}'.replace('\n',' '))

print('\n'.join(out))
