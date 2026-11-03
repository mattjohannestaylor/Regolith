# Rich blocks

Each block below is a fenced block that only Regolith draws; elsewhere it shows as code.

```rg-chart
type: bar
title: Notes per month
labels: [Jan, Feb, Mar]
series:
  - name: 2026
    values: [12, 18, 15]
```

```rg-html
<div style="padding: 8px; border: 1px solid var(--rg-border)">
  <strong>A safe HTML block</strong> with a <a href="#end">link</a>.
</div>
```

```rg-svg
<svg viewBox="0 0 120 40" xmlns="http://www.w3.org/2000/svg"><circle cx="20" cy="20" r="14"/><path d="M50 20 H110" stroke="currentColor"/></svg>
```

```html
<script>alert("this stays code")</script>
```
