# Code and math

Inline code `let x = 1;` and a fenced block:

```rust
fn main() {
    println!("hello");
}
```

A list inside a fence must not continue when you press Enter:

```
- not a list item
- really not
```

Inline math $E = mc^2$ and a block:

$$
\int_0^1 x^2 \, dx = \tfrac{1}{3}
$$

A diagram:

```mermaid
flowchart LR
  A[Write] --> B{Link?}
  B -->|yes| C[Backlinks]
  B -->|no| D[Keep writing]
```

Footnote reference.[^1]

[^1]: The footnote text.
