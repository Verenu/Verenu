import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { functions, pattern } from "../../scripts/first-code.mjs";

test("names survive a new version of a dependency or the compiler", () => {
  assert.equal(
    pattern("_RNvMs5_NtCsgFX3jaOk65H_5alloc7raw_vecNtB5_11RawVecInner11finish_growCs8ZKwes1zzDd_3std"),
    "_RNvMs5_NtCs*_5alloc7raw_vecNtB*_11RawVecInner11finish_growCs*_3std",
  );
  assert.equal(pattern("sqlite3_step"), "sqlite3_step");
});

test("only functions of the program itself count", () => {
  const table = `   Num:    Value          Size Type    Bind   Vis      Ndx Name
     1: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND malloc@GLIBC_2.2.5 (2)
     2: 0000000000001000   160 OBJECT  LOCAL  DEFAULT   10 table
     3: 0000000000002000    16 FUNC    LOCAL  DEFAULT   14 one
     4: 0000000000002000    16 FUNC    LOCAL  DEFAULT   14 same_code`;
  assert.deepEqual([...functions(table)], [[0x2000, ["one", "same_code"]]]);
});

test("every line of the list is one safe name for the linker script", () => {
  const names = readFileSync(new URL("../../src-tauri/linux/first-code.txt", import.meta.url), "utf8").trimEnd().split("\n");
  assert.ok(names.length > 1000);
  assert.deepEqual(names.filter((name) => !/^[\w.$*]+$/.test(name)), []);
  assert.equal(new Set(names).size, names.length);
});
