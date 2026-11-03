Constructs inside code or HTML must not be recognized.

Inline code: `[[not a link]]` `#not-a-tag` `==not highlighted==` `%%not a comment%%` `$not math$` `![[not an embed]]` `^not-an-id`.

```text
[[not a link]]
#not-a-tag
==not highlighted==
%%not a comment%%
$not math$
![[not an embed]]
text ^not-an-id
```

    [[indented code is code too]] #not-a-tag

<span>[[not a link]] #not-a-tag ==not highlighted==</span>

<code>#not-a-tag [[not a link]]</code>

A URL: https://example.com/page#fragment and a markdown link [x](https://example.com/#anchor).

Currency: $5 and $10 and $5.99 stay literal.
