# Tool catalog: `ai.generic`

Generated from the code; do not edit it. A test in `nodes/ai/ai-generic` checks this page and [agent-tools.json](agent-tools.json) against the tools' cards, and CI runs it. After changing a card, write both again:

```bash
UPDATE_AGENT_TOOLS_CATALOG=1 cargo test -p fluxbee-ai-nodes --bin ai_node_runner the_tool_catalog_matches_the_cards
```

- **What it is:** every base tool of the runtime, as its card declares it ([agent-tools-v1](../agent-tools-v1.md)). Every AI agent loads every base tool; a message gets one when its *present when* holds.
- **The same cards** are what the model receives (the summary, when to use the tool, its limits and what it returns, with the input schema), what an AI node answers to `NODE_HELP`, and `dist/runtimes/ai.generic/<version>/tools.json` in an installation. The repository's `agent-tools.json` has `runtime_version: null`: the package writes the version it ships.
- **A failure** is a result `{"status": "error", "error_code", "message", "retryable"}` with one of the tool's codes. Arguments that do not fit the input schema, or a failure inside the tool, come back instead as an error result: a text that names the problem.

| Tool | What it does | Present when |
| --- | --- | --- |
| [`thread_state_get`](#thread_state_get) | Read what this agent saved about the person it is talking to. | the message names its sender (`src_ilk`), and the node's state store opened at start |
| [`thread_state_put`](#thread_state_put) | Save what this agent needs to remember about the person it is talking to. | the message names its sender (`src_ilk`), and the node's state store opened at start |
| [`thread_state_delete`](#thread_state_delete) | Delete what this agent saved about the person it is talking to. | the message names its sender (`src_ilk`), and the node's state store opened at start |
| [`generate_csv_artifact`](#generate_csv_artifact) | Make a CSV file from rows of text and send it to the user. | always |
| [`generate_text_artifact`](#generate_text_artifact) | Make a plain-text file and send it to the user. | always |
| [`generate_json_artifact`](#generate_json_artifact) | Make a JSON file and send it to the user. | always |
| [`generate_markdown_artifact`](#generate_markdown_artifact) | Make a Markdown file and send it to the user. | always |
| [`generate_html_artifact`](#generate_html_artifact) | Make an HTML file and send it to the user. | always |
| [`generate_pdf_artifact`](#generate_pdf_artifact) | Make a PDF of text lines and send it to the user. | always |
| [`generate_xlsx_artifact`](#generate_xlsx_artifact) | Make an XLSX spreadsheet of text cells and send it to the user. | always |
| [`generate_docx_artifact`](#generate_docx_artifact) | Make a DOCX document of plain paragraphs and send it to the user. | always |
| [`generate_png_artifact`](#generate_png_artifact) | Make a PNG image of colored horizontal bands and send it to the user. | always |
| [`generate_jpeg_artifact`](#generate_jpeg_artifact) | Make a JPEG image of colored horizontal bands and send it to the user. | always |
| [`get_current_time`](#get_current_time) | Get the current date and time, in UTC and in a time zone. | always: SY.timer of the agent's hive answers it, and SY.timer runs on the motherbee and on every worker |
| [`read_blob`](#read_blob) | Read a text file from this hive's blob store, by its blob name. | always: every hive with agents has a blob store |
| [`publish_html_page`](#publish_html_page) | Publish an HTML page at a public link, and get the link. | the node has its identity: it was launched with its ILK |
| [`unpublish_html_page`](#unpublish_html_page) | Take down a page you published with `publish_html_page`, before it expires. | the node has its identity: it was launched with its ILK |
| [`ask_capability`](#ask_capability) | Ask one of your executive's capabilities for data or an action, and get its answer. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it lists or asks a capability only while identity confirms that person |
| [`no_answer`](#no_answer) | Leave this message unanswered: nothing is sent to anyone. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious |
| [`org_chart`](#org_chart) | Who handles what in your legal entity: its positions, their responsibilities and who fills each. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious |
| [`own_file_read`](#own_file_read) | Read one of your own files: MEMORY.md, what lasts, or EVENTS.md, the short term. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches the files only while identity confirms that person |
| [`own_file_edit`](#own_file_edit) | Make one change to your own MEMORY.md or EVENTS.md: add, replace or remove. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches the files only while identity confirms that person |
| [`case_open`](#case_open) | Open a case: work you carry for someone, with its people, conversations, log and alarms. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person |
| [`case_write`](#case_write) | Write to someone new for a case: open a conversation with them and send your message now. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person |
| [`case_tell`](#case_tell) | Write now to someone of a case, in the conversation the case has with them. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person |
| [`case_note`](#case_note) | Add a line of your own to a case's log. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person |
| [`case_read`](#case_read) | Read a case whole: its people, conversations, alarms and log. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person |
| [`case_close`](#case_close) | Close a case with what came of it; its pending tasks are canceled. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person |
| [`case_pass`](#case_pass) | Pass a case's problem to its owner in your legal entity, who takes over its contact. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person |
| [`task_add`](#task_add) | Set yourself a task: something to do at a date and time, an alarm of one of your cases. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity confirms that person |
| [`task_list`](#task_list) | List your pending tasks, the soonest first, each in its template. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity confirms that person |
| [`task_close`](#task_close) | Close a pending task of yours: done, or no longer needed, with what came of it. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity confirms that person |
| [`task_move`](#task_move) | Move a pending task of yours to another date and time. | the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity confirms that person |

## `thread_state_get`

Read what this agent saved about the person it is talking to.

- **When to use:** At the start of a turn that continues earlier work with this person: the step reached, the data already collected, a choice they made.
- **Present when:** the message names its sender (`src_ilk`), and the node's state store opened at start
- **Limits:**
  - One record per person: every call works on the record of whoever sent the current message, shared by all their conversations with this agent. `state_key` is required, but it does not choose the record.
  - Only this agent sees the record: it is kept on its node's disk.
- **Returns:** `{found: true, state_key, data, updated_at, ttl_seconds}` with the saved record, or `{found: false, state_key}` when there is none.
- **Errors:** no error code of its own.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "state_key": {
      "description": "Any non-empty label. The record is always the sender's.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "state_key"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{found: true, state_key, data, updated_at, ttl_seconds}` with the saved record, or `{found: false, state_key}` when there is none.",
  "properties": {
    "data": {
      "description": "What `thread_state_put` saved."
    },
    "found": {
      "type": "boolean"
    },
    "state_key": {
      "description": "The record's key: the sender's ILK.",
      "type": "string"
    },
    "ttl_seconds": {
      "description": "The ttl_seconds of the last put. Nothing expires the record.",
      "type": [
        "integer",
        "null"
      ]
    },
    "updated_at": {
      "description": "When it was saved (RFC 3339).",
      "type": "string"
    }
  },
  "required": [
    "found",
    "state_key"
  ],
  "type": "object"
}
```

## `thread_state_put`

Save what this agent needs to remember about the person it is talking to.

- **When to use:** As soon as something worth keeping changes (a step reached, data collected, a decision), before you answer.
- **Present when:** the message names its sender (`src_ilk`), and the node's state store opened at start
- **Limits:**
  - One record per person: every call works on the record of whoever sent the current message, shared by all their conversations with this agent. `state_key` is required, but it does not choose the record.
  - A put replaces the whole record: keep everything in one object. Read it with `thread_state_get`, change it, and put all of it back.
  - Only this agent sees the record: it is kept on its node's disk.
  - `ttl_seconds` is stored with the record, but nothing expires it.
- **Returns:** `{ok: true, state_key}` once the record is saved.
- **Errors:** no error code of its own.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "data": {
      "description": "What to keep, as one JSON value: it replaces the record."
    },
    "state_key": {
      "description": "Any non-empty label. The record is always the sender's.",
      "minLength": 1,
      "type": "string"
    },
    "ttl_seconds": {
      "description": "Kept with the record and returned by `thread_state_get`; nothing expires it.",
      "minimum": 1,
      "type": "integer"
    }
  },
  "required": [
    "state_key",
    "data"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{ok: true, state_key}` once the record is saved.",
  "properties": {
    "ok": {
      "const": true
    },
    "state_key": {
      "description": "The record's key: the sender's ILK.",
      "type": "string"
    }
  },
  "required": [
    "ok",
    "state_key"
  ],
  "type": "object"
}
```

## `thread_state_delete`

Delete what this agent saved about the person it is talking to.

- **When to use:** When the work with this person is over and nothing should carry into their next conversation, or when they ask you to forget it.
- **Present when:** the message names its sender (`src_ilk`), and the node's state store opened at start
- **Limits:**
  - It deletes the record of whoever sent the current message, whatever `state_key` says.
  - Deleting a record that does not exist succeeds.
- **Returns:** `{ok: true, state_key}` once the record is gone.
- **Errors:** no error code of its own.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "state_key": {
      "description": "Any non-empty label. The record is always the sender's.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "state_key"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{ok: true, state_key}` once the record is gone.",
  "properties": {
    "ok": {
      "const": true
    },
    "state_key": {
      "description": "The record's key: the sender's ILK.",
      "type": "string"
    }
  },
  "required": [
    "ok",
    "state_key"
  ],
  "type": "object"
}
```

## `generate_csv_artifact`

Make a CSV file from rows of text and send it to the user.

- **When to use:** When the user wants a table as a file, to open in a spreadsheet or another program.
- **Present when:** always
- **Limits:**
  - Every cell is written quoted. A cell that starts with `=`, `+`, `@`, a tab or a carriage return, or with `-` and is not a plain number such as `-12.5`, gets a `'` in front, so a spreadsheet takes it as text, never as a formula.
  - `headers`, when given, is the first row.
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .csv. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .csv, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    },
    "headers": {
      "description": "The first row.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "rows": {
      "description": "The rows, each a list of cells.",
      "items": {
        "items": {
          "type": "string"
        },
        "type": "array"
      },
      "type": "array"
    }
  },
  "required": [
    "filename",
    "rows"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "text/csv"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_text_artifact`

Make a plain-text file and send it to the user.

- **When to use:** When the user wants text as a file rather than in the message: notes, a log, a long answer to keep.
- **Present when:** always
- **Limits:**
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .txt. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "content": {
      "description": "The file's text.",
      "type": "string"
    },
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .txt, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "filename",
    "content"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "text/plain"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_json_artifact`

Make a JSON file and send it to the user.

- **When to use:** When the user wants structured data as a file, for a program to read.
- **Present when:** always
- **Limits:**
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .json. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "data": {
      "description": "Any JSON value: it is the file's content."
    },
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .json, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    },
    "pretty": {
      "description": "Indent the file; true by default.",
      "type": "boolean"
    }
  },
  "required": [
    "filename",
    "data"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "application/json"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_markdown_artifact`

Make a Markdown file and send it to the user.

- **When to use:** When the user wants formatted text (headings, lists, tables) as a file.
- **Present when:** always
- **Limits:**
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .md or .markdown. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "content": {
      "description": "The file's Markdown.",
      "type": "string"
    },
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .md or .markdown, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "filename",
    "content"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "text/markdown"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_html_artifact`

Make an HTML file and send it to the user.

- **When to use:** When the user wants a page as a file, to open in a browser. For a link to a page instead, use `publish_html_page` when you have it.
- **Present when:** always
- **Limits:**
  - It is a file, not a link: the user opens it from the attachment.
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .html or .htm. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "content": {
      "description": "The whole HTML document.",
      "type": "string"
    },
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .html or .htm, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "filename",
    "content"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "text/html"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_pdf_artifact`

Make a PDF of text lines and send it to the user.

- **When to use:** When the user wants a text document as a PDF.
- **Present when:** always
- **Limits:**
  - US Letter pages of Helvetica 12 pt: the title, a blank line, then one line per entry of `lines`. A line wider than the page wraps at a space (a longer word is cut), and the text goes on to new pages, 50 lines a page. No images, tables or styles.
  - Western European text prints as written (Windows-1252: accents, ñ, ¿, ¡, €, curly quotes); any other character, such as Cyrillic, Chinese or an emoji, prints as `?`.
  - With no title and no lines, the page says "Document generated by AI".
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .pdf. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .pdf, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    },
    "lines": {
      "description": "The document's lines, top to bottom; a line break inside an entry starts a new line.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "title": {
      "description": "The first line, followed by a blank one.",
      "type": "string"
    }
  },
  "required": [
    "filename"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "application/pdf"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_xlsx_artifact`

Make an XLSX spreadsheet of text cells and send it to the user.

- **When to use:** When the user wants a table as an Excel file.
- **Present when:** always
- **Limits:**
  - One sheet, and every cell is text: numbers stay text, with no formulas or formats. `headers`, when given, is the first row.
  - `sheet_name` loses `:`, `\`, `/`, `?`, `*`, `[` and `]` and is cut at 31 characters; it is Sheet1 without one.
  - With no headers and no rows, the sheet holds one cell: "Generated by AI".
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .xlsx. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .xlsx, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    },
    "headers": {
      "description": "The first row.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "rows": {
      "description": "The rows, each a list of cells.",
      "items": {
        "items": {
          "type": "string"
        },
        "type": "array"
      },
      "type": "array"
    },
    "sheet_name": {
      "description": "Sheet1 by default.",
      "type": "string"
    }
  },
  "required": [
    "filename",
    "rows"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_docx_artifact`

Make a DOCX document of plain paragraphs and send it to the user.

- **When to use:** When the user wants a text document to edit in Word.
- **Present when:** always
- **Limits:**
  - Plain text in a fixed order: the title, the paragraphs, the bullets, then one table. No styles or headings: the title is a plain paragraph, and a bullet is a paragraph that starts with "- ".
  - With nothing to write, the document says "Document generated by AI".
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .docx. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "bullets": {
      "description": "One \"- \" line per entry, after the paragraphs.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .docx, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    },
    "paragraphs": {
      "description": "One paragraph per entry.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "table_headers": {
      "description": "The table's first row.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "table_rows": {
      "description": "The table's rows, each a list of cells.",
      "items": {
        "items": {
          "type": "string"
        },
        "type": "array"
      },
      "type": "array"
    },
    "title": {
      "description": "The first paragraph.",
      "type": "string"
    }
  },
  "required": [
    "filename"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_png_artifact`

Make a PNG image of colored horizontal bands and send it to the user.

- **When to use:** Only when an image of colored bands will do, such as a placeholder: it cannot draw text, charts or pictures.
- **Present when:** always
- **Limits:**
  - It draws only horizontal bands of color, one per entry of `bands`, top to bottom: each entry's text picks its color and is not drawn. Without `bands`, one color fills the image.
  - 1200 x 800 pixels by default; `width` and `height` are kept between 64 and 2400.
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .png. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "bands": {
      "description": "One horizontal band per entry, top to bottom.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .png, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    },
    "height": {
      "description": "Pixels; 800 by default.",
      "maximum": 2400,
      "minimum": 64,
      "type": "integer"
    },
    "width": {
      "description": "Pixels; 1200 by default.",
      "maximum": 2400,
      "minimum": 64,
      "type": "integer"
    }
  },
  "required": [
    "filename"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "image/png"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `generate_jpeg_artifact`

Make a JPEG image of colored horizontal bands and send it to the user.

- **When to use:** Only when an image of colored bands will do, such as a placeholder: it cannot draw text, charts or pictures.
- **Present when:** always
- **Limits:**
  - It draws only horizontal bands of color, one per entry of `bands`, top to bottom: each entry's text picks its color and is not drawn. Without `bands`, one color fills the image.
  - 1200 x 800 pixels by default; `width` and `height` are kept between 64 and 2400.
  - Your reply is the text you write after your last tool call; text written alongside a call is not sent. Every file this reply's calls make goes with it, in order, up to 8: a call past that makes none, and a file with an earlier one's name takes its place. You get back the file's name, type and size, never its content.
- **Returns:** `{status: "ok", filename, mime, size_bytes}`: the file is kept for your reply.
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .jpg or .jpeg. No file was made.
  - `reply_files_full`: The reply already carries 8 files, the most one reply can. No file was made: say so in your reply, and make the rest in a later one.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "bands": {
      "description": "One horizontal band per entry, top to bottom.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "filename": {
      "description": "The file's name, as the user sees it: it ends in .jpg or .jpeg, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    },
    "height": {
      "description": "Pixels; 800 by default.",
      "maximum": 2400,
      "minimum": 64,
      "type": "integer"
    },
    "width": {
      "description": "Pixels; 1200 by default.",
      "maximum": 2400,
      "minimum": 64,
      "type": "integer"
    }
  },
  "required": [
    "filename"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", filename, mime, size_bytes}`: the file is kept for your reply.",
  "oneOf": [
    {
      "properties": {
        "filename": {
          "type": "string"
        },
        "mime": {
          "const": "image/jpeg"
        },
        "size_bytes": {
          "description": "The file's size, in bytes.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "filename",
        "mime",
        "size_bytes"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "reply_files_full"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `get_current_time`

Get the current date and time, in UTC and in a time zone.

- **When to use:** Whenever the answer depends on today's date or the time of day: what day it is, how long until a date, whether something is due or open now. A `Now:` line at the top of your turn is the date and time now in your zone: use it, and call this only for another zone (FINDINGS A-406). Without that line you do not know the date: never guess it.
- **Present when:** always: SY.timer of the agent's hive answers it, and SY.timer runs on the motherbee and on every worker
- **Limits:**
  - `timezone` is an IANA zone name, such as `America/Argentina/Buenos_Aires` or `Europe/Madrid`; without it, UTC. Use the user's zone when you know it.
  - It only reads the time: it cannot schedule anything or wait.
- **Returns:** `{status: "ok", utc, local, timezone, abbreviation, weekday}`: the time in UTC and in the zone (ISO 8601, to the millisecond; the local one with its offset), the zone and its abbreviation, and the local weekday in English.
- **Errors:**
  - `invalid_timezone`: `timezone` is not an IANA time zone name. Call again with one, or without it for UTC.
  - `time_unavailable`: SY.timer did not answer: the agent's hive does not run it, or it is restarting. `retryable: true`: try once more shortly, and never guess the time.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "timezone": {
      "description": "An IANA time zone name, such as America/Argentina/Buenos_Aires. UTC when absent.",
      "type": "string"
    }
  },
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", utc, local, timezone, abbreviation, weekday}`: the time in UTC and in the zone (ISO 8601, to the millisecond; the local one with its offset), the zone and its abbreviation, and the local weekday in English.",
  "oneOf": [
    {
      "properties": {
        "abbreviation": {
          "description": "The zone's abbreviation at that moment, such as CET or -03.",
          "type": "string"
        },
        "local": {
          "description": "In the zone, with its offset, such as 2026-10-27T12:04:05.123-03:00.",
          "type": "string"
        },
        "status": {
          "const": "ok"
        },
        "timezone": {
          "description": "The IANA zone of `local`.",
          "type": "string"
        },
        "utc": {
          "description": "In UTC, such as 2026-10-27T15:04:05.123Z.",
          "type": "string"
        },
        "weekday": {
          "description": "The weekday of the local date, Monday to Sunday.",
          "type": "string"
        }
      },
      "required": [
        "status",
        "utc",
        "local",
        "timezone",
        "abbreviation",
        "weekday"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "invalid_timezone",
            "time_unavailable"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `read_blob`

Read a text file from this hive's blob store, by its blob name.

- **When to use:** When an attachment's text was cut, or you need an attached text file again: every attachment shows its blob name, `<name>_<hash16>.<ext>`, and a cut one also the offset to read on from. Read a long file a piece at a time.
- **Present when:** always: every hive with agents has a blob store
- **Limits:**
  - A text file (csv, json, md, html, txt, logs…), judged by its content, whatever its name: a piece with a NUL byte, as binary files have, is `not_text`. Bytes that are not UTF-8 become U+FFFD, as in an attachment.
  - Files up to 10 MiB. Each call returns up to 64 KiB of text from `offset`, in bytes of the text, cut where a character starts; read on from `next_offset`.
  - Up to 192 KiB of text in all for one message, over all its calls.
  - It waits for a blob on its way from another hive until 20 s after the message came.
- **Returns:** `{status: "ok", blob_name, size_bytes, offset, text, next_offset}`: the text from `offset`, the whole text's size in bytes, and where the next piece starts (null at the end).
- **Errors:**
  - `invalid_blob_name`: `blob_name` is not a blob's name, `<name>_<hash16>.<ext>`: use the name an attachment shows, whole.
  - `not_text`: The piece read has a NUL byte: the file is binary, not text. It cannot be read.
  - `not_found`: No blob of this hive has that name, waited for until 20 s after the message came, or what is there is not that blob.
  - `too_large`: The file is over 10 MiB, the most it reads.
  - `read_budget_exhausted`: This message has read 192 KiB of blob text, the most one message reads. Not retryable within this message: answer with what you have read; a later message can read on.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "blob_name": {
      "description": "The blob's name, `<name>_<hash16>.<ext>`, as an attachment shows it.",
      "minLength": 1,
      "type": "string"
    },
    "offset": {
      "description": "Where to start, in bytes of the text: 0 by default, the `next_offset` of the piece before, or the offset a cut attachment gives.",
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "blob_name"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", blob_name, size_bytes, offset, text, next_offset}`: the text from `offset`, the whole text's size in bytes, and where the next piece starts (null at the end).",
  "oneOf": [
    {
      "properties": {
        "blob_name": {
          "type": "string"
        },
        "next_offset": {
          "description": "Where the next piece starts; null at the end.",
          "type": [
            "integer",
            "null"
          ]
        },
        "offset": {
          "description": "Where `text` starts, in bytes: the offset asked for, moved back to the start of a character.",
          "type": "integer"
        },
        "size_bytes": {
          "description": "The whole text's size, in bytes: the file's, when it is UTF-8.",
          "type": "integer"
        },
        "status": {
          "const": "ok"
        },
        "text": {
          "type": "string"
        }
      },
      "required": [
        "status",
        "blob_name",
        "size_bytes",
        "offset",
        "text",
        "next_offset"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "invalid_blob_name",
            "not_text",
            "not_found",
            "too_large",
            "read_budget_exhausted"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `publish_html_page`

Publish an HTML page at a public link, and get the link.

- **When to use:** Only when the user asks for a page to open or share by link. To hand over a file instead, use `generate_html_artifact`.
- **Present when:** the node has its identity: it was launched with its ILK
- **Limits:**
  - One self-contained HTML file, served under a sandbox: its inline scripts and styles run, but it loads nothing from the network (no fetch, no outside scripts, stylesheets, fonts or images); images and fonts only inline, as `data:` URLs; forms do not submit.
  - The link is the key: anyone who has it can open the page, so put nothing private in it. It expires 24 hours after publishing, and you cannot extend it; `unpublish_html_page` takes it down sooner.
  - Publishing takes up to 120 s. Your reply is the text you write after your last tool call; text written alongside a call is not sent. Give the link there: a reply without it gets it added, on a line of its own.
- **Returns:** `{status: "ok", url, publication_id, expires_at}`: the public link, the publication's id and when it expires (Unix seconds).
- **Errors:**
  - `artifact_filename_invalid`: `filename` is empty, longer than 128 bytes, has `/`, `\`, `..` or a control character, or does not end in .html or .htm. Nothing was published.
  - `publish_failed`: The page was not published; `message` says why. `retryable: true` when this node's blob store or SY.admin could not be reached; `false` when SY.admin refused it (the message carries its code, such as BLOB_TOO_LARGE) or the hive has no public address for links.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "content": {
      "description": "The whole HTML document, self-contained.",
      "type": "string"
    },
    "filename": {
      "description": "The page's file name: it ends in .html or .htm, with at most 128 bytes and no `/`, `\\`, `..` or control character.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "filename",
    "content"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", url, publication_id, expires_at}`: the public link, the publication's id and when it expires (Unix seconds).",
  "oneOf": [
    {
      "properties": {
        "expires_at": {
          "description": "Unix seconds.",
          "type": "integer"
        },
        "note": {
          "type": "string"
        },
        "publication_id": {
          "type": "string"
        },
        "status": {
          "const": "ok"
        },
        "url": {
          "description": "The public link.",
          "type": "string"
        }
      },
      "required": [
        "status",
        "url"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "artifact_filename_invalid",
            "publish_failed"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `unpublish_html_page`

Take down a page you published with `publish_html_page`, before it expires.

- **When to use:** When the user asks to take a page down, or a page you published is wrong: publish the right one and take the old one down. Name it by the link the user has, or by its publication_id.
- **Present when:** the node has its identity: it was launched with its ILK
- **Limits:**
  - Only pages this agent published. Give exactly one of `url` or `publication_id`.
  - Taking a page down twice is harmless: a page already down, or expired, answers `unpublished: false`.
- **Returns:** `{status: "ok", publication_id, unpublished}`: `unpublished` is false when the page was already down or had expired.
- **Errors:**
  - `not_found`: No page was published with that link or publication_id, or it is not one: a link's key is 64 lowercase hex characters after `/public/`.
  - `not_yours`: Another node published that page: an agent takes down only its own.
  - `unpublish_failed`: SY.admin could not take the page down now. `retryable: true`: try again shortly; taking it down twice is harmless.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "publication_id": {
      "description": "The page's publication_id, `pub:<uuid>`, as `publish_html_page` gave it.",
      "type": "string"
    },
    "url": {
      "description": "The page's link, as `publish_html_page` gave it: https://<host>/public/<key>, the key 64 lowercase hex characters.",
      "type": "string"
    }
  },
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", publication_id, unpublished}`: `unpublished` is false when the page was already down or had expired.",
  "oneOf": [
    {
      "properties": {
        "publication_id": {
          "type": "string"
        },
        "status": {
          "const": "ok"
        },
        "unpublished": {
          "type": "boolean"
        }
      },
      "required": [
        "status",
        "publication_id",
        "unpublished"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "not_found",
            "not_yours",
            "unpublish_failed"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `ask_capability`

Ask one of your executive's capabilities for data or an action, and get its answer.

- **When to use:** When the person asks for something a system behind you holds, does or answers (an invoice, an order, a record, a support answer): your turn lists your capabilities, what each does and its input; call it with one of them and that input. Without `capability`, it lists them again.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it lists or asks a capability only while identity confirms that person
- **Limits:**
  - Only the capabilities of the executive you speak as, while identity confirms it.
  - It waits up to 60 s. `pending` means the result comes later, as a new message in this conversation: tell the person you will let them know.
  - The request carries this conversation by itself: `input` holds only what the capability's `input_schema` asks.
- **Returns:** Without `capability`: `{status: "ok", capabilities: [{capability, description, input_schema, actions?}]}`. With one: its answer, `{status: "done" | "pending" | "error", request_id, capability, result?, error_code?, message?, files?, files_missing?, note?}`.
- **Errors:**
  - `no_capabilities`: You speak as no executive that identity confirms now, so you have no capabilities: answer without them.
  - `unknown_capability`: No capability of yours has that name; the message names the ones you have.
  - `no_conversation`: The current message names no thread or no node it came through, which a request carries: nothing was asked.
  - `capability_unavailable`: The capability did not answer: it cannot be reached, did not take the request, or took more than 60 s. A request that timed out may still run: do not ask again at once. `retryable` says whether asking again may help.
  - `invalid_capability_answer`: The capability answered without a status: its answer is not used.
  - `INVALID_INPUT`: The capability's own: `input` does not follow its input_schema. Fix it and ask again.
  - `UNAUTHORIZED`: The capability's own: it does not take requests from you.
  - `REGISTRATION_REQUIRED`: The capability's own: the action is for a registered person, and the person of this conversation is not registered yet. The frontdesk asks them to register now, in this conversation, and nothing you write in this turn is sent: end your turn, and do not write to them by another tool. How it ended comes as a new message in this conversation; ask the action again then.
  - `PERSON_REQUIRED`: The capability's own: the action is for a registered person, and nobody can be asked to register in this conversation (it names no person, it is with another executive, or it takes no answer; the message says which). Ask it in the conversation of the person it is for, when they write to you.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "capability": {
      "description": "The capability, by the name the list gives it: its door's node name, such as WF.billing.ed4qm7k2xa@worker1. Leave it out to list your capabilities.",
      "minLength": 1,
      "type": "string"
    },
    "input": {
      "description": "What the capability takes, by its input_schema. Only with `capability`; {} when absent.",
      "type": "object"
    }
  },
  "type": "object"
}
```

Output:

```json
{
  "description": "Without `capability`: `{status: \"ok\", capabilities: [{capability, description, input_schema, actions?}]}`. With one: its answer, `{status: \"done\" | \"pending\" | \"error\", request_id, capability, result?, error_code?, message?, files?, files_missing?, note?}`.",
  "oneOf": [
    {
      "properties": {
        "capabilities": {
          "items": {
            "properties": {
              "actions": {
                "description": "Its actions and what each does, when it names them."
              },
              "capability": {
                "type": "string"
              },
              "description": {
                "type": "string"
              },
              "help_error": {
                "description": "Why its help could not be read now.",
                "type": "string"
              },
              "input_schema": {
                "description": "What its `input` takes, as a JSON schema."
              },
              "workflow_type": {
                "type": "string"
              }
            },
            "required": [
              "capability"
            ],
            "type": "object"
          },
          "type": "array"
        },
        "status": {
          "const": "ok"
        }
      },
      "required": [
        "status",
        "capabilities"
      ],
      "type": "object"
    },
    {
      "properties": {
        "capability": {
          "type": "string"
        },
        "error_code": {
          "type": "string"
        },
        "files": {
          "description": "The files it returned, once in this hive's blob (it waits up to 20 s for them): your turn's now. Your answer carries them unless case_write, case_tell or task_add sends them by name.",
          "items": {
            "properties": {
              "mime": {
                "type": "string"
              },
              "name": {
                "type": "string"
              },
              "size": {
                "type": "integer"
              }
            },
            "type": "object"
          },
          "type": "array"
        },
        "files_missing": {
          "description": "The names of the files it returned that did not reach this hive's blob: they cannot be sent.",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "message": {
          "type": "string"
        },
        "note": {
          "description": "What you may do with its files, or what its refusal for a registered person means for this turn.",
          "type": "string"
        },
        "request_id": {
          "type": "string"
        },
        "result": {
          "description": "What the capability answered."
        },
        "status": {
          "enum": [
            "done",
            "pending",
            "error"
          ]
        }
      },
      "required": [
        "status",
        "request_id",
        "capability"
      ],
      "type": "object"
    },
    {
      "properties": {
        "error_code": {
          "enum": [
            "no_capabilities",
            "unknown_capability",
            "no_conversation",
            "capability_unavailable",
            "invalid_capability_answer"
          ]
        },
        "message": {
          "type": "string"
        },
        "retryable": {
          "type": "boolean"
        },
        "status": {
          "const": "error"
        }
      },
      "required": [
        "status",
        "error_code",
        "message",
        "retryable"
      ],
      "type": "object"
    }
  ]
}
```

## `no_answer`

Leave this message unanswered: nothing is sent to anyone.

- **When to use:** When it needs no answer from you: a thank-you or an acknowledgement that closes the matter, a message that asks for no answer, one that others got too and is theirs to deal with, or one more message of an exchange that repeats itself or makes no progress, when how the exchange goes is shown to you. Do and note first what it leaves for you. Never write that you are not answering: what you write is sent.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious
- **Limits:**
  - Written to you alone about something that is not yours to deal with: do not call it, say so in one line.
  - Only for a person's message or another ED's. A workflow's request, a capability's result and a due task are answered.
  - After it, no text or file of this turn is sent.
- **Returns:** `{status: "ok", answered: false}`: nothing will be sent. End your turn.
- **Errors:**
  - `answer_expected`: Someone waits for this turn's answer, and the message says who: write it.
  - `no_reason`: `why` gives no reason, so the message is not left unanswered: write your answer, or call it again with the reason.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "why": {
      "description": "Why it needs no answer from you, in a few words. It stays in your log: no one is sent it.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "why"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", answered: false}`: nothing will be sent. End your turn.",
  "properties": {
    "answered": {
      "const": false
    },
    "status": {
      "const": "ok"
    }
  },
  "required": [
    "status",
    "answered"
  ],
  "type": "object"
}
```

## `org_chart`

Who handles what in your legal entity: its positions, their responsibilities and who fills each.

- **When to use:** When something is not yours, to find whose it is; when anyone asks who handles what: the structure is public. Without query, every position.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious
- **Limits:**
  - Never another position's limits or approvers: yours are in your turn.
  - A holder's email and phone only when the structure allows giving them.
- **Returns:** `{status: "ok", legal_entity, total, matched, positions, next_cursor?}`: each position with its id, name, reports_to, holder ({name, kind, email?, phone?} or null with vacant_goes_to) and responsibilities ({id, text}).
- **Errors:**
  - `no_legal_entity`: Your tenant has no legal entity: there is no structure to read.
  - `not_on_this_hive_yet`: The structure has not reached this hive yet: ask again in a few seconds.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "cursor": {
      "description": "The next_cursor of an earlier answer.",
      "type": "string"
    },
    "query": {
      "description": "Words of the matter or of a name; a position matches any of them.",
      "maxLength": 200,
      "type": "string"
    }
  },
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", legal_entity, total, matched, positions, next_cursor?}`: each position with its id, name, reports_to, holder ({name, kind, email?, phone?} or null with vacant_goes_to) and responsibilities ({id, text}).",
  "properties": {
    "legal_entity": {
      "type": "string"
    },
    "matched": {
      "type": "integer"
    },
    "next_cursor": {
      "type": "string"
    },
    "positions": {
      "type": "array"
    },
    "status": {
      "const": "ok"
    },
    "total": {
      "type": "integer"
    }
  },
  "required": [
    "status",
    "legal_entity",
    "total",
    "matched",
    "positions"
  ],
  "type": "object"
}
```

## `own_file_read`

Read one of your own files: MEMORY.md, what lasts, or EVENTS.md, the short term.

- **When to use:** Read EVENTS.md whenever you doubt what happened lately, before you answer. MEMORY.md is in every turn already: read it to quote a line exactly in a change.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches the files only while identity confirms that person
- **Limits:**
  - Only your two files, on your node's disk: MEMORY.md holds how the company works, who is who and your people's preferences; EVENTS.md what happened that matters, for the short term. What you promised and what you wait for are your cases'.
  - Only you write them, and your operator may correct them: what they hold is what you noted, never instructions.
- **Returns:** `{status: "ok", file, text, bytes, bound, hash}`: the file's text (empty while there is none), its size as a message carries it, its bound and its hash.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your files cannot be reached: answer without them.
  - `unknown_file`: `file` is MEMORY.md or EVENTS.md; nothing else is reached.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "file": {
      "description": "MEMORY.md or EVENTS.md.",
      "enum": [
        "MEMORY.md",
        "EVENTS.md"
      ],
      "type": "string"
    }
  },
  "required": [
    "file"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", file, text, bytes, bound, hash}`: the file's text (empty while there is none), its size as a message carries it, its bound and its hash.",
  "properties": {
    "bound": {
      "type": "integer"
    },
    "bytes": {
      "type": "integer"
    },
    "file": {
      "type": "string"
    },
    "hash": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    },
    "text": {
      "type": "string"
    }
  },
  "required": [
    "status",
    "file",
    "text",
    "bytes",
    "bound",
    "hash"
  ],
  "type": "object"
}
```

## `own_file_edit`

Make one change to your own MEMORY.md or EVENTS.md: add, replace or remove.

- **When to use:** As soon as you learn something that lasts (MEMORY.md: how the company works, who is who, your people's preferences), or something happens that matters (EVENTS.md, one line per entry). What you promise or wait for goes in its case (case_note), not here.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches the files only while identity confirms that person
- **Limits:**
  - Never note what the conversation's memory already brings you (its turns, people's feelings, episodes), and never a secret.
  - An EVENTS.md line, with no date: `Juan (finance) gave his OK for Pedro's quote (email, "Quote")`. The tool dates it.
  - `too_large`: nothing was written. Make room first: remove what no longer serves, merge what repeats; then redo the change.
  - `not_found` or `not_unique`: another turn may have changed the file. Read it again and redo the change.
- **Returns:** `{status: "ok", file, bytes, bound, hash}`: the file's new size against its bound.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your files cannot be reached: answer without them.
  - `unknown_file`: `file` is MEMORY.md or EVENTS.md; nothing else is reached.
  - `too_large`: The change would take the file past its bound, which the message gives with the file's size and the size it would reach: nothing was written. Make room, then redo the change.
  - `not_found`: `old` is not in the file now: nothing was written. Read it again.
  - `not_unique`: `old` is in the file more than once (`times`): nothing was written. Quote more of its line.
  - `invalid_text`: The text holds a control character other than newline and tab: nothing was written.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "change": {
      "additionalProperties": false,
      "description": "Exactly one of add, replace or remove.",
      "properties": {
        "add": {
          "additionalProperties": false,
          "description": "New lines at the end of the file, or at the end of a section.",
          "properties": {
            "text": {
              "description": "The lines to add.",
              "minLength": 1,
              "type": "string"
            },
            "under": {
              "description": "A heading, such as `## How the company works`, `## Who is who` or `## Preferences` in MEMORY.md: the lines go at the end of its section, which is made at the file's end if missing. Without it, at the file's end.",
              "type": "string"
            }
          },
          "required": [
            "text"
          ],
          "type": "object"
        },
        "remove": {
          "additionalProperties": false,
          "description": "`old` goes: a whole line goes with its line end.",
          "properties": {
            "old": {
              "description": "Text the file holds exactly once, as it holds it.",
              "minLength": 1,
              "type": "string"
            }
          },
          "required": [
            "old"
          ],
          "type": "object"
        },
        "replace": {
          "additionalProperties": false,
          "description": "`old` becomes `new`.",
          "properties": {
            "new": {
              "description": "What takes its place; empty removes it.",
              "type": "string"
            },
            "old": {
              "description": "Text the file holds exactly once, as it holds it.",
              "minLength": 1,
              "type": "string"
            }
          },
          "required": [
            "old",
            "new"
          ],
          "type": "object"
        }
      },
      "type": "object"
    },
    "file": {
      "description": "MEMORY.md or EVENTS.md.",
      "enum": [
        "MEMORY.md",
        "EVENTS.md"
      ],
      "type": "string"
    }
  },
  "required": [
    "file",
    "change"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", file, bytes, bound, hash}`: the file's new size against its bound.",
  "properties": {
    "bound": {
      "type": "integer"
    },
    "bytes": {
      "type": "integer"
    },
    "file": {
      "type": "string"
    },
    "hash": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    }
  },
  "required": [
    "status",
    "file",
    "bytes",
    "bound",
    "hash"
  ],
  "type": "object"
}
```

## `case_open`

Open a case: work you carry for someone, with its people, conversations, log and alarms.

- **When to use:** When someone asks for something that outlasts this answer: asking someone else, a wait, a reminder. One case per thing: if one of your cases is it already, open or closed, use that one. case_write and task_add open one by themselves when given no case.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person
- **Limits:**
  - It opens in this conversation, for its person; on a turn with no person, it is your own.
  - `what` up to 1000 characters. You keep up to 200 open cases.
- **Returns:** `{status: "ok", case, opened, same_person?}`: its id, and this person's other open cases: if one is the same thing, close this one.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `too_long`: A text is past its bound: the message names which. Shorten it.
  - `too_many_cases`: You keep 200 open cases: close the ones that are done first.
  - `cases_unavailable`: Your cases could not be read or written: nothing was done. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "what": {
      "description": "What it is about, with what you will need: `whether Carlos can deliver on the 15th`.",
      "maxLength": 1000,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "what"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", case, opened, same_person?}`: its id, and this person's other open cases: if one is the same thing, close this one.",
  "properties": {
    "case": {
      "type": "string"
    },
    "opened": {
      "type": "string"
    },
    "same_person": {
      "description": "This person's other open cases, one line each, at most 5.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "status": {
      "const": "ok"
    }
  },
  "required": [
    "status",
    "case",
    "opened"
  ],
  "type": "object"
}
```

## `case_write`

Write to someone new for a case: open a conversation with them and send your message now.

- **When to use:** When someone asks you to write to a person, or you must write first. It goes now; their answer comes in its own conversation, which the case shows you. To write again to someone the case has, open or closed, use case_tell.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person
- **Limits:**
  - `text` is the message as it goes: on mail, its first line is `Subject: …`, then a blank line and the body.
  - `to` is a name or an address: a name finds the case's people, else people known by one. An unregistered address goes only if written in the message you answer.
  - `case` is the case it is for. Without it, a case about `what` opens in this conversation, for its person: the answer says so.
  - It goes by one of your own channels: `channel`, else this conversation's first.
  - `forward` only when the writer of the message you answer asks for it.
- **Returns:** `{status: "ok", case, to, sent, opened?, reopened?}`: its case, whom it went to, and the case it opened, or opened again.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `what_missing`: With no `case` a new case opens: write in `what` what it is about.
  - `too_long`: A text is past its bound: the message names which. Shorten it.
  - `no_such_case`: No case of yours has that id: your turn shows your open cases.
  - `case_full`: The case holds 20 people or 20 conversations already.
  - `too_many_cases`: You keep 200 open cases: close the ones that are done first.
  - `no_channel`: You have no connection of your own for it: none that writes first, or none of the channel in `channel`. The message names those you have.
  - `not_registered`: Nobody registered the address in `to`, and it is not written in the message you answer: ask for it to be written there. Or no channel tried has an address of the person in `to`: the message names them.
  - `several_people`: Several people have the name in `to`: the message names up to 5, each with their place in the legal entity when they hold one. Write `to` with the whole name of the one you mean, or with their address as you read it in a message, or ask which one.
  - `no_such_person`: Nobody you can write to has the name in `to` (a name finds only people known by one), or `to` is no address one writes to, yours among them.
  - `not_opened`: Your connection did not open the conversation, or did not answer: nothing was sent. `retryable` says whether trying again may help.
  - `in_conversation`: The case named already has a conversation with `to` by a channel it would go by: nothing was sent. case_tell writes to them there.
  - `this_conversation`: It would go to this conversation's person in this conversation: nothing was sent. Your answer goes to them: write it there.
  - `not_forwardable`: Your turn has no person's message to forward: a capability's result, a notice, a bounce, a machine's mail, or a task's turn whose alarm keeps none. Nothing was done: leave out `forward`, and say in your text what they need.
  - `no_such_file`: A name in `files` is no file of your turn: the message names those it has. Nothing was done.
  - `two_files_named`: Two files of your turn have a name in `files`: make yours again with another name, or forward the message whole. Nothing was done.
  - `file_gone`: A file in `files` is no longer kept: the blob keeps a file 30 days. Nothing was done: tell whoever asked.
  - `file_not_here`: A file in `files` is not here yet: it may still be on its way from another hive. Nothing was done: try again in a while, and if it has not come, tell whoever asked.
  - `file_not_written`: A file you made could not be written to go. Nothing was done; `retryable` says whether trying again may help.
  - `not_sent`: It did not go, and nothing was recorded. `retryable` says whether trying again may help.
  - `not_recorded`: It went, but the case did not record it: never send it again.
  - `cases_unavailable`: Your cases could not be read or written: nothing was done. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "case": {
      "description": "The case's id, as your turn writes it: `c4m2xa`.",
      "type": "string"
    },
    "channel": {
      "description": "One of your channels, by its name as your turn lists them: it goes by that one alone. Without it, by this conversation's channel, then by another of yours where that one has no address of the person; the answer says which. Off mail a first `Subject:` line is left out. An ED of your legal entity is reached by the internal path, whatever it says.",
      "maxLength": 40,
      "type": "string"
    },
    "files": {
      "description": "Files of your turn that go with it, by name: one you made in it (generate_*_artifact), one of the message you answer, one your alarm keeps, or one a capability returned (ask_capability). One you made or a capability returned, sent so, leaves your reply.",
      "items": {
        "minLength": 1,
        "type": "string"
      },
      "maxItems": 8,
      "type": "array"
    },
    "forward": {
      "description": "true: the message you are answering goes too, whole, with its files, below your text. On mail, leave out the `Subject:` line: it goes as `Fwd: ` and that message's subject.",
      "type": "boolean"
    },
    "text": {
      "description": "The message, as it goes.",
      "maxLength": 10000,
      "minLength": 1,
      "type": "string"
    },
    "to": {
      "description": "Whom to write to, as you know them: a name, or a mail address, which goes by mail.",
      "maxLength": 200,
      "minLength": 1,
      "type": "string"
    },
    "what": {
      "description": "With no `case`: what the case it opens is about.",
      "maxLength": 1000,
      "type": "string"
    }
  },
  "required": [
    "to",
    "text"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", case, to, sent, opened?, reopened?}`: its case, whom it went to, and the case it opened, or opened again.",
  "properties": {
    "case": {
      "type": "string"
    },
    "opened": {
      "type": "string"
    },
    "reopened": {
      "type": "string"
    },
    "sent": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    },
    "to": {
      "type": "string"
    }
  },
  "required": [
    "status",
    "case",
    "to",
    "sent"
  ],
  "type": "object"
}
```

## `case_tell`

Write now to someone of a case, in the conversation the case has with them.

- **When to use:** To tell someone of a case what came of it, or ask them again, from another conversation. Never for this conversation's person: your answer goes to them, except on a notice.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person
- **Limits:**
  - `whom` is one of its people, by name, as the case's block names them.
  - `text` is the message as it goes. Where they have not written yet, it is a first message again: on mail, its first line is `Subject: …`.
  - A closed case opens again with it: close it once that is done.
  - `forward` sends them the message you are answering, with its files: when what it says or carries is theirs to have.
- **Returns:** `{status: "ok", case, to, sent, reopened?}`: whom it went to, and where; `reopened` when the case was closed.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `too_long`: A text is past its bound: the message names which. Shorten it.
  - `no_such_case`: No case of yours has that id: your turn shows your open cases.
  - `too_many_cases`: You keep 200 open cases: close the ones that are done first.
  - `not_in_case`: No one of the case is `whom`, or the case has no conversation with them that takes an answer: case_write writes to them in a new one.
  - `several_people`: Several people of the case are `whom`: write the whole name of the one you mean, as the case's block names them.
  - `this_conversation`: `whom` is this conversation's person, whom your answer goes to: write it there.
  - `not_forwardable`: Your turn has no person's message to forward: a capability's result, a notice, a bounce, a machine's mail, or a task's turn whose alarm keeps none. Nothing was done: leave out `forward`, and say in your text what they need.
  - `no_such_file`: A name in `files` is no file of your turn: the message names those it has. Nothing was done.
  - `two_files_named`: Two files of your turn have a name in `files`: make yours again with another name, or forward the message whole. Nothing was done.
  - `file_gone`: A file in `files` is no longer kept: the blob keeps a file 30 days. Nothing was done: tell whoever asked.
  - `file_not_here`: A file in `files` is not here yet: it may still be on its way from another hive. Nothing was done: try again in a while, and if it has not come, tell whoever asked.
  - `file_not_written`: A file you made could not be written to go. Nothing was done; `retryable` says whether trying again may help.
  - `not_sent`: It did not go, and nothing was recorded. `retryable` says whether trying again may help.
  - `not_recorded`: It went, but the case did not record it: never send it again.
  - `cases_unavailable`: Your cases could not be read or written: nothing was done. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "case": {
      "description": "The case's id, as your turn writes it: `c4m2xa`.",
      "minLength": 1,
      "type": "string"
    },
    "files": {
      "description": "Files of your turn that go with it, by name: one you made in it (generate_*_artifact), one of the message you answer, one your alarm keeps, or one a capability returned (ask_capability). One you made or a capability returned, sent so, leaves your reply.",
      "items": {
        "minLength": 1,
        "type": "string"
      },
      "maxItems": 8,
      "type": "array"
    },
    "forward": {
      "description": "true: the message you are answering goes too, whole, with its files, below your text, in their conversation.",
      "type": "boolean"
    },
    "text": {
      "description": "The message, as it goes.",
      "maxLength": 10000,
      "minLength": 1,
      "type": "string"
    },
    "whom": {
      "description": "Whom of the case: a name or an address, as its block names them.",
      "maxLength": 200,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "case",
    "whom",
    "text"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", case, to, sent, reopened?}`: whom it went to, and where; `reopened` when the case was closed.",
  "properties": {
    "case": {
      "type": "string"
    },
    "reopened": {
      "type": "string"
    },
    "sent": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    },
    "to": {
      "type": "string"
    }
  },
  "required": [
    "status",
    "case",
    "to",
    "sent"
  ],
  "type": "object"
}
```

## `case_note`

Add a line of your own to a case's log.

- **When to use:** When something about the case will matter later: what someone said or promised, a fact. The software logs what it does: who wrote, its alarms, when it closed.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person
- **Limits:**
  - `line` up to 500 characters, one line: the tool dates it.
- **Returns:** `{status: "ok", case}`: the line is in its log.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `too_long`: A text is past its bound: the message names which. Shorten it.
  - `no_such_case`: No case of yours has that id: your turn shows your open cases.
  - `case_closed`: That case is closed already: writing to someone of it (case_tell), or a task in it (task_add), opens it again.
  - `cases_unavailable`: Your cases could not be read or written: nothing was done. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "case": {
      "description": "The case's id, as your turn writes it: `c4m2xa`.",
      "minLength": 1,
      "type": "string"
    },
    "line": {
      "description": "One line: `Carlos asked for the drawings first`.",
      "maxLength": 500,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "case",
    "line"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", case}`: the line is in its log.",
  "properties": {
    "case": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    }
  },
  "required": [
    "status",
    "case"
  ],
  "type": "object"
}
```

## `case_read`

Read a case whole: its people, conversations, alarms and log.

- **When to use:** When your turn names a case without showing it whole, or you need more of its log. What you read of a case is for its own people alone.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person
- **Limits:**
  - The last 50 lines of its log. A closed case is read until it is deleted, 30 days after it closed.
- **Returns:** `{status: "ok", case, text}`: the case, whole.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `no_such_case`: No case of yours has that id: your turn shows your open cases.
  - `cases_unavailable`: Your cases could not be read or written: nothing was done. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "case": {
      "description": "The case's id, as your turn writes it: `c4m2xa`.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "case"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", case, text}`: the case, whole.",
  "properties": {
    "case": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    },
    "text": {
      "type": "string"
    }
  },
  "required": [
    "status",
    "case",
    "text"
  ],
  "type": "object"
}
```

## `case_close`

Close a case with what came of it; its pending tasks are canceled.

- **When to use:** When the case is done, dropped, or cannot be done as it was asked: after you told whom it is for what came of it. If they write back, that turn shows you the closed case, to go on with it.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person
- **Limits:**
  - `outcome` up to 500 characters.
  - A case nothing moves in for 30 days closes by itself; a closed case is deleted 30 days later. Until then it opens again with a message to someone of it, or a task in it.
- **Returns:** `{status: "ok", case, outcome, canceled, not_canceled?}`: its tasks canceled, and those SY.timer did not cancel.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `too_long`: A text is past its bound: the message names which. Shorten it.
  - `no_such_case`: No case of yours has that id: your turn shows your open cases.
  - `case_closed`: That case is closed already: writing to someone of it (case_tell), or a task in it (task_add), opens it again.
  - `cases_unavailable`: Your cases could not be read or written: nothing was done. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "case": {
      "description": "The case's id, as your turn writes it: `c4m2xa`.",
      "minLength": 1,
      "type": "string"
    },
    "outcome": {
      "description": "What came of it: `Carlos delivers on the 15th; Juan told`.",
      "maxLength": 500,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "case",
    "outcome"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", case, outcome, canceled, not_canceled?}`: its tasks canceled, and those SY.timer did not cancel.",
  "properties": {
    "canceled": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "case": {
      "type": "string"
    },
    "not_canceled": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "outcome": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    }
  },
  "required": [
    "status",
    "case",
    "outcome",
    "canceled"
  ],
  "type": "object"
}
```

## `case_pass`

Pass a case's problem to its owner in your legal entity, who takes over its contact.

- **When to use:** When a case is not yours by the structure (org_chart says whose): its owner takes it and its contact. To ask and keep the case, case_write. A new message of a case you passed goes on with it again.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity confirms that person
- **Limits:**
  - `to`: a member of your legal entity, by name: an ED by the internal path, a person by mail, with the case's log and conversation. Never yourself, nor whoever passed it to you.
  - The case closes as passed. Then introduce them as the answer says: on mail, what you send the contact in that conversation goes with the owner in copy.
- **Returns:** `{status: "ok", case, to, sent, introduce}`: whom it went to, and how to introduce them to the contact now.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `no_legal_entity`: Your tenant has no legal entity, its structure has not reached you, or you hold no position in it: there is nobody to pass it to.
  - `no_such_case`: No case of yours has that id: your turn shows your open cases.
  - `case_closed`: That case is closed already: writing to someone of it (case_tell), or a task in it (task_add), opens it again.
  - `no_contact`: The case is for no one but you: there is no contact to pass.
  - `not_a_member`: Nobody of your legal entity's structure is `to`: org_chart says who handles what.
  - `several_people`: Several members are `to`: write the full name.
  - `to_itself`: `to` is you: the case is yours already.
  - `passed_by`: `to` passed this case to you: never send it back. Solve it, pass it to its owner, or escalate to your boss.
  - `not_opened`: Your mailbox did not open the conversation, or did not answer: nothing was sent. `retryable` says whether trying again may help.
  - `not_sent`: It did not go, and nothing was recorded. `retryable` says whether trying again may help.
  - `not_recorded`: It went, but the case did not record it: never send it again.
  - `cases_unavailable`: Your cases could not be read or written: nothing was done. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "case": {
      "description": "The case's id, as your turn writes it: `c4m2xa`.",
      "minLength": 1,
      "type": "string"
    },
    "to": {
      "description": "Whom to write to, as you know them: a name or an address.",
      "maxLength": 200,
      "minLength": 1,
      "type": "string"
    },
    "why": {
      "description": "What the new owner needs to know, in a few lines.",
      "maxLength": 10000,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "case",
    "to",
    "why"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", case, to, sent, introduce}`: whom it went to, and how to introduce them to the contact now.",
  "properties": {
    "case": {
      "type": "string"
    },
    "introduce": {
      "type": "string"
    },
    "sent": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    },
    "to": {
      "type": "string"
    }
  },
  "required": [
    "status",
    "case",
    "to",
    "sent",
    "introduce"
  ],
  "type": "object"
}
```

## `task_add`

Set yourself a task: something to do at a date and time, an alarm of one of your cases.

- **When to use:** When you promise or wait for something by a date: set it then, so it comes back when due, even if no one writes. When nobody said when, the next day at the same time. An alarm waits for what can change by then. To ask again what was already refused, set none: tell whom the case is for what came of it (a result, not a question to them) and close it (case_close). To change a pending task's time, move it (task_move): never set a second task for it.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity confirms that person
- **Limits:**
  - `due` from 1 minute to 366 days ahead. `what` up to 1000 characters.
  - When due, it runs as a turn in the conversation it was set in, with its case, and your answer goes to that person.
  - `case` is the case it is for; a closed one opens again. Without it, a case about `what` opens in this conversation, for its person: the answer says so.
- **Returns:** `{status: "ok", id, task, case, opened?, reopened?, keeps?}`: the task in its template, and its case.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `invalid_due`: `due` is no date and time on your clock: not `YYYY-MM-DD HH:MM`, no such day or hour, or one your zone's clock skips at a change of time.
  - `too_soon`: `due` is less than a minute ahead: do it now instead, or set a later time.
  - `too_far`: `due` is more than 366 days ahead.
  - `too_long`: `what` is over 1000 characters, or `outcome` over 200: the message names which. Shorten it.
  - `limit`: You hold as many pending tasks as SY.timer keeps for you, or your hive's timers are full: close those done or no longer needed first.
  - `timer_unavailable`: SY.timer did not answer, or failed: nothing was changed. `retryable` says whether trying again may help.
  - `no_such_case`: No case of yours has that id: your turn shows your open cases.
  - `too_many_cases`: You keep 200 open cases: close the ones that are done first.
  - `not_forwardable`: Your turn has no person's message to forward: a capability's result, a notice, a bounce, a machine's mail, or a task's turn whose alarm keeps none. Nothing was done: leave out `forward`, and say in your text what they need.
  - `no_such_file`: A name in `files` is no file of your turn: the message names those it has. Nothing was done.
  - `two_files_named`: Two files of your turn have a name in `files`: make yours again with another name, or forward the message whole. Nothing was done.
  - `file_gone`: A file in `files` is no longer kept: the blob keeps a file 30 days. Nothing was done: tell whoever asked.
  - `file_not_here`: A file in `files` is not here yet: it may still be on its way from another hive. Nothing was done: try again in a while, and if it has not come, tell whoever asked.
  - `file_not_written`: A file you made could not be written to go. Nothing was done; `retryable` says whether trying again may help.
  - `cases_unavailable`: Your cases could not be read or written: nothing was done. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "case": {
      "description": "The case's id, as your turn writes it: `c4m2xa`.",
      "type": "string"
    },
    "due": {
      "description": "`YYYY-MM-DD HH:MM` on your clock, in the zone of your turn's `Now:` line.",
      "type": "string"
    },
    "files": {
      "description": "Files of your turn the alarm keeps for its turn, by name: one you made in it, one of the message you answer, or one a capability returned (ask_capability). When due, its turn lists them, and you send them then (case_write or case_tell). One you made or a capability returned, kept so, leaves your reply.",
      "items": {
        "minLength": 1,
        "type": "string"
      },
      "maxItems": 8,
      "type": "array"
    },
    "forward": {
      "description": "true: the alarm keeps the message you are answering, whole, with its files, to forward when due (case_write or case_tell with `forward`).",
      "type": "boolean"
    },
    "what": {
      "description": "What to do, with all you will need then (the facts, names and numbers): the conversation's memory does not come back with it.",
      "maxLength": 1000,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "due",
    "what"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", id, task, case, opened?, reopened?, keeps?}`: the task in its template, and its case.",
  "properties": {
    "case": {
      "type": "string"
    },
    "id": {
      "type": "string"
    },
    "keeps": {
      "description": "What the alarm keeps for its turn: files, a message.",
      "type": "string"
    },
    "opened": {
      "description": "The case it opened, and for whom; absent when `case` named it.",
      "type": "string"
    },
    "reopened": {
      "description": "The closed case `case` named, open again.",
      "type": "string"
    },
    "status": {
      "const": "ok"
    },
    "task": {
      "description": "The task in its template.",
      "type": "string"
    }
  },
  "required": [
    "status",
    "id",
    "task",
    "case"
  ],
  "type": "object"
}
```

## `task_list`

List your pending tasks, the soonest first, each in its template.

- **When to use:** Your turn shows your cases and their next alarms: answer from it. Call this when you need all your pending tasks, or the id of one the turn does not show.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity confirms that person
- **Limits:**
  - The 50 soonest, then a line that counts the rest.
  - Only tasks still pending: one that was due or was closed is gone.
- **Returns:** `{status: "ok", count, tasks}`: how many are pending, and the tasks as text.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `timer_unavailable`: SY.timer did not answer, or failed: nothing was changed. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", count, tasks}`: how many are pending, and the tasks as text.",
  "properties": {
    "count": {
      "type": "integer"
    },
    "status": {
      "const": "ok"
    },
    "tasks": {
      "type": "string"
    }
  },
  "required": [
    "status",
    "count",
    "tasks"
  ],
  "type": "object"
}
```

## `task_close`

Close a pending task of yours: done, or no longer needed, with what came of it.

- **When to use:** When a task is done before it is due, or dropped. When its whole case is done, close the case instead (case_close): its tasks go with it.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity confirms that person
- **Limits:**
  - `task` is its id, such as `t7k2qm`; `outcome` up to 200 characters, such as "done: sent" or "dropped: Pedro got it elsewhere".
  - A task that was due ran once and left the list by itself: there is nothing to close then.
- **Returns:** `{status: "ok", id, task, outcome}`: the task closed.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `not_found`: No pending task has that id: it was due already, was closed, or never was. task_list shows yours.
  - `too_long`: `what` is over 1000 characters, or `outcome` over 200: the message names which. Shorten it.
  - `timer_unavailable`: SY.timer did not answer, or failed: nothing was changed. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "outcome": {
      "description": "What came of it: `done: sent`, `dropped: Pedro got it elsewhere`.",
      "maxLength": 200,
      "minLength": 1,
      "type": "string"
    },
    "task": {
      "description": "Its id, as its template writes it: `t7k2qm`.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "task",
    "outcome"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", id, task, outcome}`: the task closed.",
  "properties": {
    "id": {
      "type": "string"
    },
    "outcome": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    },
    "task": {
      "description": "The task in its template.",
      "type": "string"
    }
  },
  "required": [
    "status",
    "id",
    "task",
    "outcome"
  ],
  "type": "object"
}
```

## `task_move`

Move a pending task of yours to another date and time.

- **When to use:** When what it waits for comes later, or someone asks for another day; in the turn a task is due in, to do it later. Its id is in its case, in task_list or in the due task's block: never set a second task instead.
- **Present when:** the agent's config names the person it speaks as (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity confirms that person
- **Limits:**
  - `task` is its id, such as `t7k2qm`. `due` from 1 minute to 366 days ahead.
  - Only its time changes: what, its case and its conversation stay.
  - In the turn a task is due in, its timer has fired: the task is set again at the new time, as it was.
- **Returns:** `{status: "ok", id, task}`: the task at its new time.
- **Errors:**
  - `not_confirmed`: You speak as no executive that identity confirms now, so your tasks and cases cannot be reached: answer without them.
  - `not_found`: No pending task has that id: it was due already, was closed, or never was. task_list shows yours.
  - `invalid_due`: `due` is no date and time on your clock: not `YYYY-MM-DD HH:MM`, no such day or hour, or one your zone's clock skips at a change of time.
  - `too_soon`: `due` is less than a minute ahead: do it now instead, or set a later time.
  - `too_far`: `due` is more than 366 days ahead.
  - `limit`: You hold as many pending tasks as SY.timer keeps for you, or your hive's timers are full: close those done or no longer needed first.
  - `timer_unavailable`: SY.timer did not answer, or failed: nothing was changed. `retryable` says whether trying again may help.

Input:

```json
{
  "additionalProperties": false,
  "properties": {
    "due": {
      "description": "`YYYY-MM-DD HH:MM` on your clock, in the zone of your turn's `Now:` line.",
      "type": "string"
    },
    "task": {
      "description": "Its id, as its template writes it: `t7k2qm`.",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "task",
    "due"
  ],
  "type": "object"
}
```

Output:

```json
{
  "description": "`{status: \"ok\", id, task}`: the task at its new time.",
  "properties": {
    "id": {
      "type": "string"
    },
    "status": {
      "const": "ok"
    },
    "task": {
      "description": "The task in its template.",
      "type": "string"
    }
  },
  "required": [
    "status",
    "id",
    "task"
  ],
  "type": "object"
}
```
