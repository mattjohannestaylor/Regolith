# Queries

```rg-query
from: tasks
where:
  status: open
  due: { before: today+7d }
sort: [due, -priority]
view: tasks
```

```rg-query
from: notes
where:
  tags: { contains: demo }
sort: -modified
columns: [name, folder, modified]
view: table
limit: 20
```

```rg-query
from: notes
where: { orphan: true }
view: count
```
