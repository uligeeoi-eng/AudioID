"""Executes (EXPLAIN) every SQL statement found in the Rust sources against the real schema.

usage: python3 tools/audit/sqlcheck.py <rust dir>
Statements built with format!() are expanded with the same fragments the code uses.
"""
import re, sqlite3, pathlib, tomllib, sys

R = pathlib.Path(sys.argv[1])
core = R / 'crates/audioid-core/src'
con = sqlite3.connect(':memory:')
con.executescript((core / 'db/migrations/001_init.sql').read_text(encoding='utf-8'))
print('schema executes in SQLite', sqlite3.sqlite_version)

for f in list(R.rglob('Cargo.toml')) + [R / 'deny.toml', R / 'rust-toolchain.toml', R / 'clippy.toml', R / '.cargo/config.toml']:
    try:
        tomllib.loads(f.read_text(encoding='utf-8'))
        print('toml ok   ', f.relative_to(R))
    except Exception as e:
        print('TOML ERROR', f, e)

COLS = 'id, display_name, size_bytes, duration_ms, duration_exact, status, outdated_reason, error_code, compiled_at_ms, added_at_ms, source_ok, dup_of, dup_group, warn_flags'
PREV = "CASE WHEN outdated_reason IS NOT NULL THEN 'outdated' WHEN error_code IS NOT NULL THEN 'failed' WHEN fp_bytes IS NOT NULL THEN 'compiled' ELSE 'new' END"
INDEXABLE = '(algo_version = 1 AND fp_bytes IS NOT NULL AND dup_of IS NULL)'
ordered = [  # context-specific first
    ('tracks{w}{and}{extra}', 'tracks WHERE 1=1'),
    ('tracks{w}{and}', 'tracks WHERE '),
    ('WHERE {}', 'WHERE ' + INDEXABLE),
    ('SELECT {} FROM tracks', 'SELECT ' + COLS + ' FROM tracks'),
    ('{TRACK_COLS}', COLS), ('{PREVIOUS_STATUS_SQL}', PREV), ('{w}', ''), ('{limit}', '10'), ('{offset}', '0'),
    ('{col}', 'name_sort'), ('{dir}', 'ASC'), ('{ALGO_VERSION}', '1'), ('{ROW_SQL}', 'SELECT c.id FROM collections c'),
    ('IN ({})', 'IN (?,?)'),
]
lit = re.compile(r'"((?:[^"\\]|\\.)*)"', re.S)
checked = failed = skipped = 0
seen = set()
for f in sorted(core.rglob('*.rs')):
    for m in lit.finditer(f.read_text(encoding='utf-8')):
        s = re.sub(r'\\\n\s*', '', m.group(1))
        s = s.replace('\\n', '\n').replace('\\"', '"').replace("\\'", "'").replace('\\\\', '\\').strip()
        if not re.match(r'(?is)^(SELECT|UPDATE|INSERT|DELETE|WITH)\b', s):
            continue
        if s.upper().startswith('SELECT') and ' FROM ' not in s.upper():
            continue
        for k, v in ordered:
            s = s.replace(k, v)
        if '{' in s:
            skipped += 1
            print('  skipped (unresolved interpolation):', f.name, s[:90].replace('\n', ' '))
            continue
        if s in seen:
            continue
        seen.add(s)
        numbered = sorted({int(x) for x in re.findall(r'\?(\d+)', s)})
        if numbered:
            s2 = re.sub(r'\?(\d+)', r':p\1', s)
            binding = {f'p{i}': None for i in numbered}
        else:
            s2 = s
            binding = [None] * len(re.findall(r'\?', s))
        try:
            con.execute('EXPLAIN ' + s2, binding)
            checked += 1
        except Exception as e:
            failed += 1
            print(f'  SQL ERROR in {f.relative_to(R)}: {e}\n     {s[:240]!r}')
print(f'SQL statements checked: {checked}, failed: {failed}, skipped: {skipped}')
