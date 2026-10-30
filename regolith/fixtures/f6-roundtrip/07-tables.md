| Left | Center | Right |
|:-----|:------:|------:|
| a | b | c |
| longer cell | mid | 1 |

Unformatted padding that must not be touched on open:

|A|B|C|
|-|-|-|
|1|22|333|
|4444|5|6|

No outer pipes:

Name | Value
--- | ---
x | 1
y | 2

Escaped pipe and line break in a cell:

| Code | Note |
|---|---|
| `a \| b` | first line<br>second line |
| **bold** and [[Link]] | ~~struck~~ and `code` |

Ragged rows (must not be padded unless this table is edited):

| One | Two | Three |
|---|---|---|
| only one |
| a | b | c | d |

Wide and empty cells:

| 日本語 | 中文 | 한국어 |
|---|---|---|
| あ | | 가 |
| | | |
