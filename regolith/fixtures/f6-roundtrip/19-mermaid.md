```mermaid
flowchart TD
    A[Start] --> B{Choice}
    B -->|yes| C[Done]
    B -->|no| D[Retry]
    D --> B
```

```mermaid
sequenceDiagram
    Alice->>Bob: Hello
    Bob-->>Alice: Hi
```

```mermaid
classDiagram
    Animal <|-- Duck
    Animal : +int age
```

```mermaid
gantt
    title Plan
    dateFormat YYYY-MM-DD
    section One
    Task :a1, 2026-10-01, 5d
```

```mermaid
pie title Share
    "A" : 60
    "B" : 40
```

```mermaid
this is not a valid diagram
```

```mermaid
```
