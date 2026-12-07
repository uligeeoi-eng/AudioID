import re, pathlib, sys
R = pathlib.Path(sys.argv[1])
files = sorted(R.rglob('*.rs'))
out = []

# ---------- (a) bracket balance with a small lexer
def strip(src):
    res = []; i = 0; n = len(src)
    while i < n:
        c = src[i]; two = src[i:i+2]
        if two == '//':
            j = src.find('\n', i); j = n if j < 0 else j; i = j; continue
        if two == '/*':
            depth = 1; i += 2
            while i < n and depth:
                if src[i:i+2] == '/*': depth += 1; i += 2
                elif src[i:i+2] == '*/': depth -= 1; i += 2
                else: i += 1
            continue
        m = re.match(r'b?r(#*)"', src[i:i+12])
        if m:
            h = m.group(1); end = '"' + h; j = src.find(end, i + len(m.group(0)))
            i = (j + len(end)) if j >= 0 else n; continue
        if c == '"' or (c == 'b' and src[i+1:i+2] == '"'):
            i += 2 if c == 'b' else 1
            while i < n and src[i] != '"':
                i += 2 if src[i] == '\\' else 1
            i += 1; continue
        if c == "'":
            m = re.match(r"'(\\.[^']*|[^\\'])'", src[i:i+12])
            if m: i += len(m.group(0)); continue
        res.append(c); i += 1
    return ''.join(res)

bad = []
for f in files:
    s = strip(f.read_text(encoding='utf-8'))
    stack = []; ok = True
    pairs = {')':'(', ']':'[', '}':'{'}
    for ch in s:
        if ch in '([{': stack.append(ch)
        elif ch in ')]}':
            if not stack or stack.pop() != pairs[ch]: ok = False; break
    if stack: ok = False
    if not ok: bad.append(f)
out.append(f'(a) bracket balance: {len(files)} files, unbalanced: {[str(b.relative_to(R)) for b in bad] or "none"}')

# ---------- (b) mod declarations have files
missing = []
for f in files:
    s = f.read_text(encoding='utf-8')
    for m in re.finditer(r'^\s*(?:pub(?:\([a-z]+\))?\s+)?mod\s+(\w+)\s*;', s, re.M):
        name = m.group(1)
        base = f.parent if f.name in ('mod.rs', 'lib.rs', 'main.rs') else f.parent / f.stem
        if not ((base / f'{name}.rs').exists() or (base / name / 'mod.rs').exists()):
            missing.append(f'{f.relative_to(R)} -> mod {name}')
out.append(f'(b) mod declarations without a file: {missing or "none"}')
# files never declared
declared = set()
for f in files:
    s = f.read_text(encoding='utf-8')
    for m in re.finditer(r'^\s*(?:pub(?:\([a-z]+\))?\s+)?mod\s+(\w+)\s*;', s, re.M):
        base = f.parent if f.name in ('mod.rs','lib.rs','main.rs') else f.parent / f.stem
        for cand in (base/f'{m.group(1)}.rs', base/m.group(1)/'mod.rs'):
            declared.add(cand)
orphans = [str(f.relative_to(R)) for f in files if f.name not in ('lib.rs','main.rs','build.rs') and f not in declared]
out.append(f'    .rs files not reachable through any `mod`: {orphans or "none"}')

# ---------- (c) unwrap/expect/panic outside test code
viol = []
for f in files:
    rel = str(f.relative_to(R))
    if rel.endswith('testutil.rs') or '/tools/' in '/'+rel or rel.startswith('tools/'): continue
    s = f.read_text(encoding='utf-8')
    cut = s.find('#[cfg(test)]')
    body = s if cut < 0 else s[:cut]
    body = strip(body)
    for m in re.finditer(r'\.unwrap\(\)|\.expect\(|\bpanic!\(|\bunimplemented!\(|\btodo!\(', body):
        line = body.count('\n', 0, m.start()) + 1
        viol.append(f'{rel}:{line}: {m.group(0)}')
out.append(f'(c) unwrap/expect/panic!/todo! in non-test code of the libraries: {viol or "none"}')
for f in files:
    s = f.read_text(encoding='utf-8')
    if re.search(r'TODO|FIXME|XXX', s): out.append(f'    marker in {f.relative_to(R)}')

# ---------- (d) crate::path::Item resolution
core = R/'crates/audioid-core/src'
def module_file(parts):
    base = core
    for i, p in enumerate(parts):
        if (base/p).is_dir() or (base/p/'mod.rs').exists():
            base = base/p
            if i == len(parts)-1: return base/'mod.rs'
        elif (base/f'{p}.rs').exists():
            if i == len(parts)-1: return base/f'{p}.rs'
            return None
        else: return None
    return None
def defines(text, name):
    pat = rf'\b(?:fn|struct|enum|const|static|trait|type|mod|union|macro_rules!)\s+{re.escape(name)}\b'
    if re.search(pat, text): return True
    # re-exports and nested uses
    for m in re.finditer(r'pub\s+use\s+([^;]+);', text):
        if re.search(rf'\b{re.escape(name)}\b', m.group(1)): return True
    return False
unres = []
checked = 0
for f in files:
    if 'audioid-core' not in str(f): continue
    s = strip(f.read_text(encoding='utf-8'))
    for m in re.finditer(r'\buse\s+crate::([^;]+);', s):
        spec = m.group(1)
        items = []
        mm = re.match(r'([\w:]+)::\{(.*)\}\s*$', spec, re.S)
        if mm:
            prefix = mm.group(1).split('::')
            for it in re.split(r',', mm.group(2)):
                it = it.strip().split(' as ')[0].strip()
                if not it or it in ('self','*'): 
                    if it == 'self': items.append((prefix, None))
                    continue
                if '{' in it or '::' in it:
                    # nested path: take the path up to the last segment
                    segs = it.split('::'); items.append((prefix + segs[:-1], segs[-1]))
                else: items.append((prefix, it))
        else:
            segs = spec.split(' as ')[0].strip().split('::')
            items.append((segs[:-1], segs[-1]))
        for prefix, name in items:
            if name in (None, '*', 'self') or name[0].islower() and False: continue
            mf = module_file(prefix)
            checked += 1
            if mf is None:
                # maybe prefix is a type path (enum variants etc.) -> try shorter
                unres.append(f'{f.relative_to(R)}: module crate::{"::".join(prefix)} not found (for {name})'); continue
            text = mf.read_text(encoding='utf-8')
            if not defines(text, name):
                # item may be a submodule file
                if not (mf.parent/f'{name}.rs').exists() and not (mf.parent/name/'mod.rs').exists():
                    unres.append(f'{f.relative_to(R)}: crate::{"::".join(prefix)}::{name} is not defined in {mf.relative_to(R)}')
    # inline paths crate::a::b::name( or crate::a::b::Name
    for m in re.finditer(r'\bcrate::((?:[a-z_][a-z0-9_]*::)+)([A-Za-z_][A-Za-z0-9_]*)', s):
        prefix = [p for p in m.group(1).split('::') if p]; name = m.group(2)
        if f'use crate::{m.group(1)}{name}' in s: continue
        mf = module_file(prefix); checked += 1
        if mf is None: continue   # type-associated path
        if not defines(mf.read_text(encoding='utf-8'), name) and not (mf.parent/f'{name}.rs').exists() and not (mf.parent/name/'mod.rs').exists():
            unres.append(f'{f.relative_to(R)}: inline crate::{"::".join(prefix)}::{name} not defined in {mf.relative_to(R)}')
out.append(f'(d) crate-path items checked: {checked}; unresolved: {len(unres)}')
for u in sorted(set(unres)): out.append('    ' + u)
print('\n'.join(out))
