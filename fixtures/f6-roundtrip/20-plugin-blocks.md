```dataview
TABLE file.ctime FROM "Projects" WHERE status = "open"
```

```dataviewjs
dv.paragraph(dv.current().file.name)
```

```tasks
not done
due before tomorrow
```

```query
tag:#project
```

```excalidraw
{ "type": "excalidraw", "elements": [] }
```

Templater tags stay as text: <% tp.date.now("YYYY-MM-DD") %> and <%* tR += "x" %>.

Inline dataview: `= this.file.name` and `$= dv.current().file.name`.
