# Скрипти перевірки (без компілятора)

```
python3 tools/audit/plan_audit.py <тека з 00_COMMON.md> <тека rust>   # команди, події, DDL, налаштування проти 00
python3 tools/audit/hygiene.py    <тека rust>                          # дужки, mod↔файли, unwrap поза тестами, crate::шляхи
python3 tools/audit/sqlcheck.py   <тека rust>                          # увесь SQL з коду проти реальної схеми в SQLite
```
Вони замінюють `cargo check` лише частково: типи й borrow checker вони НЕ перевіряють.
