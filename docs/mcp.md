# ProCraft MCP Server

ProCraft embeds a [Model Context Protocol](https://modelcontextprotocol.io) server on Android so
that an MCP client (an AI assistant, an automation script, or a desktop tool) can paint, animate,
organize the gallery and export through the same live core the app uses. Every tool runs against
the app's real state: an open artwork's canvas, gesture/touch handler, layers, undo history,
brush library, palettes, plugins and time-lapse. Changes made over MCP show up in the app and can
be undone there, and changes made in the app are visible to MCP.

The server is **off by default**. Enable it explicitly under **Actions › Prefs › MCP Server** in
either the Full or the Pocket interface. The setting, port, LAN allowance and access token are
remembered between launches.

## Enabling on Android

1. Open **Actions › Prefs › MCP Server**.
2. Turn on **Enable MCP Server**. The server starts on `127.0.0.1:8765` (configurable port
   1024–65535) and shows its endpoint URL(s).
3. Copy the **Access token** shown in the dialog (or tap **Regenerate token** to rotate it).
4. Optional: turn on **Allow LAN connections** to bind all interfaces and reach the server from
   another device on the same network. Only IPv4 LAN addresses are advertised. Keep the token
   private; anyone on the LAN with the token can drive the app.
5. Open an artwork in ProCraft (or call `gallery.create_canvas` / `gallery.open`). Canvas tools act
   on the artwork open in the app; the gallery, brush library, palette and plugin tools work even
   with no artwork open.

The server stops when you turn it off or close the app. If it was on when the app closed it starts
again on the next launch.

## Endpoints

The embedded HTTP server exposes:

| Endpoint | Method | Purpose |
|---|---|---|
| `/mcp` | `POST` | Streamable HTTP JSON-RPC 2.0 transport |
| `/mcp` | `GET` | Streamable HTTP SSE stream for server notifications |
| `/mcp` | `DELETE` | End a Streamable HTTP session |
| `/sse` | `GET` | Legacy HTTP+SSE transport (returns an SSE stream and a messages endpoint) |
| `/ws` | `GET` | WebSocket transport (JSON-RPC text frames) |
| `/health` | `GET` | Unauthenticated liveness check: `200 OK` |

All endpoints except `/health` require `Authorization: Bearer <token>` (constant-time compared).
Requests without a valid token get `401 Unauthorized`.

Use `http://127.0.0.1:<port>/mcp` on the device itself (for example from a terminal app with
`adb forward tcp:8765 tcp:8765` to reach it from a computer), or
`http://<lan-address>:<port>/mcp` when **Allow LAN connections** is on.

## Client configuration (`mcp.json`)

Most MCP clients accept a JSON configuration listing the server. For a USB-connected device with
`adb forward tcp:8765 tcp:8765`:

```json
{
  "mcpServers": {
    "procraft": {
      "type": "http",
      "url": "http://127.0.0.1:8765/mcp",
      "headers": {
        "Authorization": "Bearer <ACCESS_TOKEN>"
      }
    }
  }
}
```

Over the LAN (with **Allow LAN connections** on; replace the address with one shown in the dialog):

```json
{
  "mcpServers": {
    "procraft": {
      "type": "http",
      "url": "http://192.168.1.42:8765/mcp",
      "headers": {
        "Authorization": "Bearer <ACCESS_TOKEN>"
      }
    }
  }
}
```

Clients that speak the legacy SSE transport can use `http://127.0.0.1:8765/sse` with the same
`Authorization` header. A quick check with `curl`:

```sh
curl -s -X POST http://127.0.0.1:8765/mcp \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json, text/event-stream" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
```

## Protocol

- JSON-RPC 2.0 methods: `initialize`, `notifications/initialized`, `ping`, `tools/list`,
  `tools/call`, `resources/list`, `resources/read`, `resources/templates/list`.
- Supported MCP protocol versions: `2025-06-18`, `2025-03-26` (default `2025-03-26`), `2024-11-05`.
- Tool errors are protocol-level `CallToolResult` errors (`isError: true`) with a JSON error
  payload (`code`, `message`, and optional `data`); unknown tools return a JSON-RPC error.
- `batch.execute` runs a list of tool calls atomically. A snapshot is taken before the batch; if
  any call fails the session state, current artwork and undo history are rolled back to the
  snapshot, and the failing call's error is returned.

## Resources

| URI | MIME type | Contents |
|---|---|---|
| `procraft://canvas/state` | `application/json` | Open artwork state, layers, view, tool, brush and selection summary |
| `procraft://layers` | `application/json` | Layer list of the open artwork |
| `procraft://brushes` | `application/json` | Brush sets and current brush |
| `procraft://palette` | `application/json` | Palettes and the default palette |
| `procraft://gallery` | `application/json` | Gallery artworks and stacks |
| `procraft://canvas/preview.png` | `image/png` | PNG preview rendered from the open canvas |

## Tips

- Coordinates for `input.*`, `select.*`, `transform.*` and `recolor.apply` are canvas pixels;
  input tools convert through the live view matrix, and input tools also accept window pixels
  where noted. `canvas.screenshot` renders the current canvas as PNG (base64 or a file);
  `scope: "full_ui"` captures the app UI instead when the host supports it, and
  `procraft://canvas/preview.png` renders a canvas preview.
- `gallery.create_canvas` followed by `brush.select`, `color.set` and `input.stroke` is the
  quickest way to paint. Every stroke and edit updates the artwork's undo stack and time-lapse.
- Export formats: PNG, JPEG, PSD, PDF, TIFF via `export.image`; GIF and APNG via
  `export.animation`; MP4 requires the host app's video encoder hook (returns an error when the
  host cannot encode video). `export.timelapse` renders the artwork's recorded time-lapse as GIF.
- `batch.execute` is atomic; use it for multi-step edits you may want to abandon together.

## Tools

The catalog below is generated from `crates/mcp/src/catalog.json`, the single source of truth for
tool names, descriptions and JSON Schemas. There are 96 tools.

### 1. `gallery.list`

List gallery artworks and stacks, newest first.

```json
{
  "type": "object",
  "properties": {
    "stack": {
      "type": "string",
      "description": "Only list inside this stack folder name"
    }
  }
}
```

### 2. `gallery.create_canvas`

Create a new blank canvas artwork in the gallery and open it as the current session.

```json
{
  "type": "object",
  "properties": {
    "width": {
      "type": "integer",
      "minimum": 1,
      "maximum": 16384
    },
    "height": {
      "type": "integer",
      "minimum": 1,
      "maximum": 16384
    },
    "name": {
      "type": "string"
    },
    "dpi": {
      "type": "number"
    },
    "background": {
      "type": "array",
      "items": {
        "type": "number"
      },
      "minItems": 3,
      "maxItems": 3,
      "description": "sRGB components 0..1"
    },
    "background_visible": {
      "type": "boolean"
    }
  },
  "required": [
    "width",
    "height"
  ]
}
```

### 3. `gallery.open`

Open an existing gallery artwork as the current session, by folder name or exact name.

```json
{
  "type": "object",
  "properties": {
    "dir": {
      "type": "string"
    },
    "name": {
      "type": "string"
    }
  }
}
```

### 4. `gallery.close`

Close the current artwork, saving it first.

```json
{
  "type": "object",
  "properties": {}
}
```

### 5. `gallery.duplicate`

Duplicate a gallery artwork folder under a new name.

```json
{
  "type": "object",
  "properties": {
    "dir": {
      "type": "string"
    }
  },
  "required": [
    "dir"
  ]
}
```

### 6. `gallery.delete`

Delete a gallery artwork folder (the current artwork is closed first if it is that one).

```json
{
  "type": "object",
  "properties": {
    "dir": {
      "type": "string"
    }
  },
  "required": [
    "dir"
  ]
}
```

### 7. `gallery.rename`

Rename a gallery artwork.

```json
{
  "type": "object",
  "properties": {
    "dir": {
      "type": "string"
    },
    "name": {
      "type": "string"
    }
  },
  "required": [
    "dir",
    "name"
  ]
}
```

### 8. `gallery.create_stack`

Create a gallery stack, optionally moving artworks into it.

```json
{
  "type": "object",
  "properties": {
    "name": {
      "type": "string"
    },
    "dirs": {
      "type": "array",
      "items": {
        "type": "string"
      }
    }
  },
  "required": [
    "name"
  ]
}
```

### 9. `gallery.move_to_stack`

Move a gallery artwork into a stack, or back to the gallery root when stack is omitted or empty.

```json
{
  "type": "object",
  "properties": {
    "dir": {
      "type": "string"
    },
    "stack": {
      "type": "string"
    }
  },
  "required": [
    "dir"
  ]
}
```

### 10. `gallery.import_image_as_canvas`

Import an image file or base64 image bytes as a new gallery canvas artwork and open it.

```json
{
  "type": "object",
  "properties": {
    "path": {
      "type": "string",
      "description": "Local file path to read"
    },
    "image_base64": {
      "type": "string"
    },
    "mime_type": {
      "type": "string"
    },
    "name": {
      "type": "string"
    }
  }
}
```

### 11. `input.pointer_down`

Put a pointer down on the canvas at a canvas-pixel position (converted through the view matrix).

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "pointer": {
      "type": "string",
      "enum": [
        "finger",
        "stylus",
        "eraser",
        "mouse"
      ]
    },
    "pressure": {
      "type": "number"
    },
    "tilt": {
      "type": "number"
    },
    "orientation": {
      "type": "number"
    },
    "id": {
      "type": "integer"
    },
    "time_ms": {
      "type": "number"
    }
  },
  "required": [
    "x",
    "y"
  ]
}
```

### 12. `input.pointer_move`

Move the active pointer to a canvas-pixel position, painting or dragging as the current tool does.

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "pressure": {
      "type": "number"
    },
    "tilt": {
      "type": "number"
    },
    "orientation": {
      "type": "number"
    },
    "id": {
      "type": "integer"
    },
    "time_ms": {
      "type": "number"
    }
  },
  "required": [
    "x",
    "y"
  ]
}
```

### 13. `input.pointer_up`

Lift the active pointer, optionally at a final canvas-pixel position.

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "pressure": {
      "type": "number"
    },
    "id": {
      "type": "integer"
    },
    "time_ms": {
      "type": "number"
    }
  }
}
```

### 14. `input.pointer_cancel`

Cancel the active pointer's gesture or stroke.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 15. `input.tap`

Tap the canvas at a canvas-pixel position (down and up).

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "pointer": {
      "type": "string",
      "enum": [
        "finger",
        "stylus",
        "eraser",
        "mouse"
      ]
    }
  },
  "required": [
    "x",
    "y"
  ]
}
```

### 16. `input.double_tap`

Double-tap the canvas at a canvas-pixel position (undo by default).

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    }
  },
  "required": [
    "x",
    "y"
  ]
}
```

### 17. `input.long_press`

Press and hold the canvas at a canvas-pixel position for the given duration (default 650 ms).

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "duration_ms": {
      "type": "number"
    },
    "pointer": {
      "type": "string",
      "enum": [
        "finger",
        "stylus",
        "eraser",
        "mouse"
      ]
    }
  },
  "required": [
    "x",
    "y"
  ]
}
```

### 18. `input.stroke`

Draw a full stroke through canvas-pixel points with the current brush and colour.

```json
{
  "type": "object",
  "properties": {
    "points": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "x": {
            "type": "number"
          },
          "y": {
            "type": "number"
          },
          "pressure": {
            "type": "number"
          },
          "tilt": {
            "type": "number"
          },
          "orientation": {
            "type": "number"
          },
          "time_ms": {
            "type": "number"
          }
        },
        "required": [
          "x",
          "y"
        ]
      },
      "description": "Canvas-pixel samples with optional pressure (0..1), tilt, orientation and time_ms"
    },
    "pointer": {
      "type": "string",
      "enum": [
        "finger",
        "stylus",
        "eraser",
        "mouse"
      ]
    },
    "end_cancel": {
      "type": "boolean"
    }
  },
  "required": [
    "points"
  ]
}
```

### 19. `input.gesture`

Perform a canvas gesture: pinch_zoom, rotate, pan, two_finger_undo, three_finger_redo, quickshape_snap_hold, scrub_to_clear, or quickfit.

```json
{
  "type": "object",
  "properties": {
    "gesture": {
      "type": "string",
      "enum": [
        "pinch_zoom",
        "rotate",
        "pan",
        "two_finger_undo",
        "three_finger_redo",
        "quickshape_snap_hold",
        "scrub_to_clear",
        "quickfit"
      ]
    },
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "dx": {
      "type": "number"
    },
    "dy": {
      "type": "number"
    },
    "scale": {
      "type": "number"
    },
    "rotation": {
      "type": "number"
    },
    "steps": {
      "type": "integer"
    }
  },
  "required": [
    "gesture"
  ]
}
```

### 20. `input.key`

Send a keyboard shortcut or named app action (undo, redo, quickshape, clear_layer, pick_colour, fit_view, actual_size, turn_view, upright, quick_menu, brush_size_up, brush_size_down, opacity_up, opacity_down, swap_colour, ...).

```json
{
  "type": "object",
  "properties": {
    "key": {
      "type": "string",
      "description": "Named shortcut, e.g. undo, redo, fit_view, actual_size, upright, quickshape, clear_layer, pick_colour"
    },
    "command": {
      "type": "boolean"
    },
    "shift": {
      "type": "boolean"
    },
    "alt": {
      "type": "boolean"
    }
  },
  "required": [
    "key"
  ]
}
```

### 21. `canvas.get_state`

Return the current canvas state: artwork name, size, dpi, view matrix, background, selection, tool, colour, brush, layer and adjustment state.

```json
{
  "type": "object",
  "properties": {}
}
```

### 22. `canvas.screenshot`

Capture a PNG screenshot of the canvas artwork or the full app UI. Returns base64 image content and optionally writes a file.

```json
{
  "type": "object",
  "properties": {
    "scope": {
      "type": "string",
      "enum": [
        "canvas",
        "full_ui"
      ],
      "description": "canvas (default) or full_ui (host screenshot, falls back to canvas)"
    },
    "max_side": {
      "type": "integer",
      "minimum": 1,
      "description": "Maximum side in pixels, default 2048"
    },
    "path": {
      "type": "string",
      "description": "Optional output PNG file path"
    },
    "return_base64": {
      "type": "boolean",
      "description": "Include base64 data in the JSON result (default true)"
    }
  }
}
```

### 23. `canvas.set_view`

Change the canvas view zoom, rotation, pan (canvas pixels), fit, actual size, or turn upright.

```json
{
  "type": "object",
  "properties": {
    "scale": {
      "type": "number",
      "description": "Relative zoom factor to apply (1 fits)"
    },
    "rotation": {
      "type": "number",
      "description": "Relative rotation in radians"
    },
    "pan_x": {
      "type": "number"
    },
    "pan_y": {
      "type": "number"
    },
    "fit": {
      "type": "boolean"
    },
    "actual_size": {
      "type": "boolean"
    },
    "turn_view": {
      "type": "number"
    },
    "upright": {
      "type": "boolean"
    },
    "center_x": {
      "type": "number"
    },
    "center_y": {
      "type": "number"
    }
  }
}
```

### 24. `canvas.crop_resize`

Crop and/or resize the canvas. Uses x, y, width, height in canvas pixels and optionally resamples to new_width x new_height.

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "width": {
      "type": "number"
    },
    "height": {
      "type": "number"
    },
    "angle": {
      "type": "number"
    },
    "resample": {
      "type": "boolean"
    },
    "new_width": {
      "type": "integer"
    },
    "new_height": {
      "type": "integer"
    },
    "dpi": {
      "type": "number"
    },
    "keep": {
      "type": "boolean"
    }
  },
  "required": [
    "width",
    "height"
  ]
}
```

### 25. `canvas.guides`

Read or change the drawing guide (grid, isometric, perspective, symmetry). Omit changes to read the guide.

```json
{
  "type": "object",
  "properties": {
    "on": {
      "type": "boolean"
    },
    "kind": {
      "type": "string",
      "enum": [
        "grid",
        "isometric",
        "perspective",
        "symmetry"
      ]
    },
    "opacity": {
      "type": "number"
    },
    "thickness": {
      "type": "number"
    },
    "size": {
      "type": "number"
    },
    "hue": {
      "type": "number"
    },
    "length": {
      "type": "string"
    },
    "unit": {
      "type": "string",
      "enum": [
        "px",
        "percent",
        "cm",
        "mm",
        "in"
      ]
    },
    "symmetry": {
      "type": "string",
      "enum": [
        "vertical",
        "horizontal",
        "quadrant",
        "radial",
        "none"
      ]
    },
    "rotational": {
      "type": "boolean"
    },
    "assisted": {
      "type": "boolean"
    },
    "centre": {
      "oneOf": [
        {
          "type": "string",
          "const": "reset"
        },
        {
          "type": "object",
          "properties": {
            "x": {
              "type": "number"
            },
            "y": {
              "type": "number"
            }
          },
          "required": [
            "x",
            "y"
          ]
        }
      ]
    },
    "turn": {
      "type": "number"
    },
    "edit": {
      "type": "string",
      "enum": [
        "begin",
        "end_keep",
        "end_cancel"
      ]
    }
  }
}
```

### 26. `canvas.text`

Add or edit text on the canvas, or inspect the text layer when only layer_id is given.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer",
      "description": "Layer id of an existing text layer to edit; omit to start new text"
    },
    "text": {
      "type": "string"
    },
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "width": {
      "type": "number"
    },
    "font": {
      "type": "string"
    },
    "style": {
      "type": "string"
    },
    "size": {
      "type": "number"
    },
    "kerning": {
      "type": "number"
    },
    "tracking": {
      "type": "number"
    },
    "leading": {
      "type": "number"
    },
    "opacity": {
      "type": "number"
    },
    "align": {
      "type": "string",
      "enum": [
        "left",
        "center",
        "right",
        "justify"
      ]
    },
    "underline": {
      "type": "boolean"
    },
    "outline": {
      "type": "boolean"
    },
    "vertical": {
      "type": "boolean"
    },
    "all_caps": {
      "type": "boolean"
    },
    "color": {
      "type": "array",
      "items": {
        "type": "number"
      },
      "minItems": 3,
      "maxItems": 3,
      "description": "sRGB components 0..1"
    },
    "keep": {
      "type": "boolean",
      "description": "Commit the edit (default true)"
    }
  }
}
```

### 27. `canvas.reference_window`

Read or change the reference window, its image or extra reference windows.

```json
{
  "type": "object",
  "properties": {
    "action": {
      "type": "string",
      "enum": [
        "get",
        "set",
        "add",
        "remove",
        "picture_set",
        "picture_clear"
      ]
    },
    "index": {
      "type": "integer"
    },
    "state": {
      "type": "object",
      "description": "ReferenceWindowState fields to change: shown, width, height, placed, x, y, shows"
    },
    "image_base64": {
      "type": "string"
    },
    "image_path": {
      "type": "string"
    }
  },
  "required": [
    "action"
  ]
}
```

### 28. `brush.list_sets`

List brush sets in the current brush library.

```json
{
  "type": "object",
  "properties": {}
}
```

### 29. `brush.list`

List brushes in a brush set, or all sets when set is omitted.

```json
{
  "type": "object",
  "properties": {
    "set": {
      "oneOf": [
        {
          "type": "integer"
        },
        {
          "type": "string"
        }
      ],
      "description": "Set index or name"
    }
  }
}
```

### 30. `brush.select`

Select the current brush by brush id, or by set index/name and brush index.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "set": {
      "oneOf": [
        {
          "type": "integer"
        },
        {
          "type": "string"
        }
      ]
    },
    "index": {
      "type": "integer"
    }
  }
}
```

### 31. `brush.set_size_opacity`

Set the current tool's brush size and/or opacity sliders (0..1).

```json
{
  "type": "object",
  "properties": {
    "size": {
      "type": "number"
    },
    "opacity": {
      "type": "number"
    }
  }
}
```

### 32. `brush.create`

Create a new plain brush in a set (default: top set) and select it.

```json
{
  "type": "object",
  "properties": {
    "set": {
      "oneOf": [
        {
          "type": "integer"
        },
        {
          "type": "string"
        }
      ]
    },
    "name": {
      "type": "string"
    }
  }
}
```

### 33. `brush.duplicate`

Duplicate a brush.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  },
  "required": [
    "id"
  ]
}
```

### 34. `brush.delete`

Delete a brush.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  },
  "required": [
    "id"
  ]
}
```

### 35. `brush.get_settings`

Get the current brush settings, or another brush's settings by id.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "keys": {
      "type": "array",
      "items": {
        "type": "string"
      }
    }
  }
}
```

### 36. `brush.update_settings`

Update the current brush (or brush by id): rename it and set studio controls by key.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "name": {
      "type": "string"
    },
    "settings": {
      "type": "object",
      "additionalProperties": {
        "type": "number"
      }
    },
    "reset": {
      "type": "boolean"
    }
  }
}
```

### 37. `brush.import`

Import brushes from a file path or base64 bytes. Supports .brush, .brushset, .brushlibrary, .abr, .gbr, .gih, .vbr, .kpp, .bundle, .sut, .sutg and ibisPaint QR png/jpg.

```json
{
  "type": "object",
  "properties": {
    "path": {
      "type": "string"
    },
    "data_base64": {
      "type": "string"
    },
    "file_name": {
      "type": "string"
    },
    "format": {
      "type": "string"
    }
  }
}
```

### 38. `brush.test_stroke`

Render a test stroke preview of a brush and return it as a PNG image.

```json
{
  "type": "object",
  "properties": {
    "brush_id": {
      "type": "integer"
    },
    "set": {
      "oneOf": [
        {
          "type": "integer"
        },
        {
          "type": "string"
        }
      ]
    },
    "index": {
      "type": "integer"
    },
    "width": {
      "type": "integer",
      "minimum": 8,
      "maximum": 2048
    },
    "height": {
      "type": "integer",
      "minimum": 8,
      "maximum": 1024
    }
  }
}
```

### 39. `layer.list`

List layers top to bottom with id, name, kind, visibility, opacity, blend, lock, clipping and mask state.

```json
{
  "type": "object",
  "properties": {}
}
```

### 40. `layer.create`

Create a new empty layer above the current layer (or above the layer with above_id) and select it.

```json
{
  "type": "object",
  "properties": {
    "name": {
      "type": "string"
    },
    "above_id": {
      "type": "integer"
    }
  }
}
```

### 41. `layer.create_group`

Create a new group containing the current layer and any picked layers (or the listed layer ids), and name it.

```json
{
  "type": "object",
  "properties": {
    "name": {
      "type": "string"
    },
    "layers": {
      "type": "array",
      "items": {
        "type": "integer"
      }
    }
  }
}
```

### 42. `layer.duplicate`

Duplicate a layer (default: current layer).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 43. `layer.delete`

Delete a layer (default: current layer).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 44. `layer.reorder`

Move a layer to a new position in the layer stack (0 is bottom).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "position": {
      "type": "integer"
    }
  },
  "required": [
    "id",
    "position"
  ]
}
```

### 45. `layer.select`

Make a layer the current layer.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  },
  "required": [
    "id"
  ]
}
```

### 46. `layer.set_props`

Change layer properties: name, visible, opacity, blend mode id, locked, alpha_locked, clipped, group_collapsed.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "name": {
      "type": "string"
    },
    "visible": {
      "type": "boolean"
    },
    "opacity": {
      "type": "number"
    },
    "blend": {
      "type": "integer"
    },
    "locked": {
      "type": "boolean"
    },
    "alpha_locked": {
      "type": "boolean"
    },
    "clipped": {
      "type": "boolean"
    },
    "group_collapsed": {
      "type": "boolean"
    }
  }
}
```

### 47. `layer.merge_down`

Merge a layer into the layer below it (default: current layer).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 48. `layer.merge_group`

Flatten a group to one layer when id is given, otherwise merge the current and picked layers.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 49. `layer.flatten`

Flatten the whole artwork into one layer, or flatten the group with id when given.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 50. `layer.clear`

Clear a layer's pixels (default: current layer).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 51. `layer.fill`

Fill a layer with a colour (default: current colour).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "color": {
      "type": "array",
      "items": {
        "type": "number"
      },
      "minItems": 3,
      "maxItems": 3,
      "description": "sRGB components 0..1"
    }
  }
}
```

### 52. `layer.invert`

Invert a layer's colours.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 53. `layer.copy`

Copy a layer's pixels (within the selection) to the internal clipboard and return them as PNG.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    }
  }
}
```

### 54. `layer.paste`

Paste the copied layer pixels, or base64 PNG image data, as a new layer above the current/above_id layer.

```json
{
  "type": "object",
  "properties": {
    "above_id": {
      "type": "integer"
    },
    "image_base64": {
      "type": "string"
    },
    "name": {
      "type": "string"
    }
  }
}
```

### 55. `layer.get_pixels`

Get a layer's pixels as PNG base64 (default: current layer).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "max_side": {
      "type": "integer"
    },
    "format": {
      "type": "string",
      "enum": [
        "png",
        "raw"
      ]
    }
  }
}
```

### 56. `layer.set_pixels`

Replace a layer's pixels from PNG base64 (or raw straight RGBA base64 with width/height).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "image_base64": {
      "type": "string"
    },
    "format": {
      "type": "string",
      "enum": [
        "png",
        "raw"
      ]
    },
    "width": {
      "type": "integer"
    },
    "height": {
      "type": "integer"
    }
  },
  "required": [
    "image_base64"
  ]
}
```

### 57. `color.set`

Set the current paint colour as sRGB 0..1 components.

```json
{
  "type": "object",
  "properties": {
    "r": {
      "type": "number"
    },
    "g": {
      "type": "number"
    },
    "b": {
      "type": "number"
    }
  },
  "required": [
    "r",
    "g",
    "b"
  ]
}
```

### 58. `color.eyedrop`

Pick the colour under a canvas pixel and set it as the current paint colour.

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    }
  },
  "required": [
    "x",
    "y"
  ]
}
```

### 59. `color.get_history`

Return the recently used colours, newest first.

```json
{
  "type": "object",
  "properties": {}
}
```

### 60. `color.fill_drop`

Flood-fill a region at a canvas pixel with a colour (default: current colour), tolerance 0..1.

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "color": {
      "type": "array",
      "items": {
        "type": "number"
      },
      "minItems": 3,
      "maxItems": 3,
      "description": "sRGB components 0..1"
    },
    "threshold": {
      "type": "number"
    },
    "commit": {
      "type": "boolean"
    }
  },
  "required": [
    "x",
    "y"
  ]
}
```

### 61. `palette.list`

List palettes with their swatches as #RRGGBB or null.

```json
{
  "type": "object",
  "properties": {}
}
```

### 62. `palette.create`

Create a palette with optional colours.

```json
{
  "type": "object",
  "properties": {
    "name": {
      "type": "string"
    },
    "colors": {
      "type": "array",
      "items": {
        "oneOf": [
          {
            "type": "string",
            "description": "#RRGGBB"
          },
          {
            "type": "array",
            "items": {
              "type": "number"
            },
            "minItems": 3,
            "maxItems": 3,
            "description": "sRGB components 0..1"
          }
        ]
      }
    }
  },
  "required": [
    "name"
  ]
}
```

### 63. `palette.update`

Rename a palette and/or replace its swatches.

```json
{
  "type": "object",
  "properties": {
    "index": {
      "type": "integer"
    },
    "name": {
      "type": "string"
    },
    "colors": {
      "type": "array",
      "items": {
        "oneOf": [
          {
            "type": "string",
            "description": "#RRGGBB"
          },
          {
            "type": "array",
            "items": {
              "type": "number"
            },
            "minItems": 3,
            "maxItems": 3,
            "description": "sRGB components 0..1"
          }
        ]
      }
    }
  },
  "required": [
    "index"
  ]
}
```

### 64. `palette.delete`

Delete a palette by index.

```json
{
  "type": "object",
  "properties": {
    "index": {
      "type": "integer"
    }
  },
  "required": [
    "index"
  ]
}
```

### 65. `adjust.apply`

Apply an adjustment to the current layer as one undo step. Categories: HSB, color balance, curves, gradient map, blurs (blur, motion blur, perspective blur), noise, sharpen, bloom, glitch, halftone, chromatic aberration, liquify, clone (layer or painted-mask).

```json
{
  "type": "object",
  "properties": {
    "adjustment": {
      "type": "string",
      "enum": [
        "hsb",
        "color_balance",
        "curves",
        "gradient_map",
        "blur",
        "motion_blur",
        "perspective_blur",
        "noise",
        "sharpen",
        "bloom",
        "glitch",
        "halftone",
        "chromatic_aberration",
        "liquify",
        "clone"
      ]
    },
    "params": {
      "type": "object",
      "description": "Adjustment parameters: hsb{hue,saturation,brightness}, color_balance{shadows,midtones,highlights}, curves{all,red,green,blue}, gradient_map{stops,amount}, blur{amount}, motion_blur{dx,dy}, perspective_blur{amount}, noise{kind,amount,scale,octaves,turbulence,multi,added}, sharpen{amount}, bloom{amount,transition,size,burn}, glitch{kind,amount,values,zoom}, halftone{kind,amount}, chromatic_aberration{kind,amount,dx,dy,a,b}, liquify{amount,strokes}, clone{source:{x,y}, strokes:[{points, pressure}]}"
    }
  },
  "required": [
    "adjustment"
  ]
}
```

### 66. `adjust.preview`

Start or update a non-destructive adjustment preview; commit or cancel it, or toggle the original view.

```json
{
  "type": "object",
  "properties": {
    "adjustment": {
      "type": "string",
      "enum": [
        "hsb",
        "color_balance",
        "curves",
        "gradient_map",
        "blur",
        "motion_blur",
        "perspective_blur",
        "noise",
        "sharpen",
        "bloom",
        "glitch",
        "halftone",
        "chromatic_aberration",
        "liquify",
        "clone"
      ]
    },
    "params": {
      "type": "object",
      "description": "Adjustment parameters: hsb{hue,saturation,brightness}, color_balance{shadows,midtones,highlights}, curves{all,red,green,blue}, gradient_map{stops,amount}, blur{amount}, motion_blur{dx,dy}, perspective_blur{amount}, noise{kind,amount,scale,octaves,turbulence,multi,added}, sharpen{amount}, bloom{amount,transition,size,burn}, glitch{kind,amount,values,zoom}, halftone{kind,amount}, chromatic_aberration{kind,amount,dx,dy,a,b}, liquify{amount,strokes}, clone{source:{x,y}, strokes:[{points, pressure}]}"
    },
    "original": {
      "type": "boolean"
    },
    "commit": {
      "type": "boolean"
    },
    "cancel": {
      "type": "boolean"
    },
    "screenshot": {
      "type": "boolean"
    },
    "max_side": {
      "type": "integer"
    },
    "scope": {
      "type": "string",
      "enum": [
        "canvas",
        "full_ui"
      ]
    }
  }
}
```

### 67. `select.automatic`

Select a contiguous colour region by tapping a canvas pixel (colour tolerance 0..1).

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "threshold": {
      "type": "number"
    },
    "mode": {
      "type": "string",
      "enum": [
        "add",
        "remove"
      ]
    }
  },
  "required": [
    "x",
    "y"
  ]
}
```

### 68. `select.freehand`

Select the polygon enclosed by a freehand path of canvas-pixel points.

```json
{
  "type": "object",
  "properties": {
    "points": {
      "type": "array",
      "items": {
        "type": "array",
        "items": {
          "type": "number"
        },
        "minItems": 2,
        "maxItems": 2,
        "description": "[x, y] in canvas pixels"
      },
      "description": "Polyline points [x, y] in canvas pixels"
    },
    "mode": {
      "type": "string",
      "enum": [
        "add",
        "remove"
      ]
    }
  },
  "required": [
    "points"
  ]
}
```

### 69. `select.shape`

Select a rectangle or ellipse between two canvas-pixel corners.

```json
{
  "type": "object",
  "properties": {
    "shape": {
      "type": "string",
      "enum": [
        "rect",
        "ellipse"
      ]
    },
    "x0": {
      "type": "number"
    },
    "y0": {
      "type": "number"
    },
    "x1": {
      "type": "number"
    },
    "y1": {
      "type": "number"
    },
    "mode": {
      "type": "string",
      "enum": [
        "add",
        "remove"
      ]
    }
  },
  "required": [
    "x0",
    "y0",
    "x1",
    "y1"
  ]
}
```

### 70. `select.feather`

Feather the selection edges by amount 0..1.

```json
{
  "type": "object",
  "properties": {
    "amount": {
      "type": "number"
    },
    "done": {
      "type": "boolean"
    }
  },
  "required": [
    "amount"
  ]
}
```

### 71. `select.invert`

Invert the current selection.

```json
{
  "type": "object",
  "properties": {}
}
```

### 72. `select.clear`

Clear the selection (select nothing).

```json
{
  "type": "object",
  "properties": {}
}
```

### 73. `select.get_bounds`

Return whether there is a selection and its bounds in canvas pixels.

```json
{
  "type": "object",
  "properties": {}
}
```

### 74. `transform.start`

Start a free transform on the current layer and return its bounding box and handles.

```json
{
  "type": "object",
  "properties": {}
}
```

### 75. `transform.apply`

Apply one transform change or finish the transform, keeping (default) or cancelling it.

```json
{
  "type": "object",
  "properties": {
    "action": {
      "type": "string",
      "enum": [
        "commit",
        "cancel",
        "apply",
        "flip_horizontal",
        "flip_vertical",
        "rotate_90_cw",
        "rotate_90_ccw",
        "rotate_180",
        "reset"
      ]
    },
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "width": {
      "type": "number"
    },
    "height": {
      "type": "number"
    },
    "angle": {
      "type": "number"
    },
    "nudge_x": {
      "type": "number"
    },
    "nudge_y": {
      "type": "number"
    },
    "kind": {
      "type": "string"
    },
    "commit": {
      "type": "boolean"
    }
  }
}
```

### 76. `transform.cancel`

Cancel the current transform and restore the layer.

```json
{
  "type": "object",
  "properties": {}
}
```

### 77. `recolor.apply`

Recolor (flood fill replacing similar colours) from a canvas pixel with a new colour, tolerance 0..1.

```json
{
  "type": "object",
  "properties": {
    "x": {
      "type": "number"
    },
    "y": {
      "type": "number"
    },
    "color": {
      "type": "array",
      "items": {
        "type": "number"
      },
      "minItems": 3,
      "maxItems": 3,
      "description": "sRGB components 0..1"
    },
    "threshold": {
      "type": "number"
    }
  },
  "required": [
    "x",
    "y",
    "color"
  ]
}
```

### 78. `history.undo`

Undo one or more steps.

```json
{
  "type": "object",
  "properties": {
    "steps": {
      "type": "integer",
      "minimum": 1
    }
  }
}
```

### 79. `history.redo`

Redo one or more steps.

```json
{
  "type": "object",
  "properties": {
    "steps": {
      "type": "integer",
      "minimum": 1
    }
  }
}
```

### 80. `history.get_stack`

Return undo/redo availability, counts, step names and the edit counter.

```json
{
  "type": "object",
  "properties": {}
}
```

### 81. `animation.toggle`

Turn Animation Assist on or off (toggles when on is omitted).

```json
{
  "type": "object",
  "properties": {
    "on": {
      "type": "boolean"
    }
  }
}
```

### 82. `animation.list_frames`

List animation frames, playback sequence, and Animation Assist settings.

```json
{
  "type": "object",
  "properties": {}
}
```

### 83. `animation.add_frame`

Add a new empty frame above the current frame.

```json
{
  "type": "object",
  "properties": {}
}
```

### 84. `animation.delete_frame`

Delete an animation frame by layer id or frame index (default: current frame).

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "integer"
    },
    "index": {
      "type": "integer"
    }
  }
}
```

### 85. `animation.set_settings`

Change Animation Assist settings: fps, onion_frames, onion_opacity, playback, blend_primary, before, after, background, foreground, pages.

```json
{
  "type": "object",
  "properties": {
    "fps": {
      "type": "integer",
      "minimum": 1,
      "maximum": 60
    },
    "onion_frames": {
      "type": "integer"
    },
    "onion_opacity": {
      "type": "number"
    },
    "playback": {
      "type": "string"
    },
    "blend_primary": {
      "type": "boolean"
    },
    "before": {
      "type": "integer"
    },
    "after": {
      "type": "integer"
    },
    "background": {
      "type": "integer"
    },
    "foreground": {
      "type": "integer"
    },
    "pages": {
      "type": "integer"
    }
  }
}
```

### 86. `export.image`

Export the artwork as PNG, JPEG, PSD, PDF or TIFF. Writes to path and/or returns base64 when possible.

```json
{
  "type": "object",
  "properties": {
    "format": {
      "type": "string",
      "enum": [
        "png",
        "jpeg",
        "psd",
        "pdf",
        "tiff"
      ]
    },
    "path": {
      "type": "string"
    },
    "layers": {
      "type": "boolean"
    },
    "quality": {
      "type": "integer"
    },
    "return_base64": {
      "type": "boolean"
    }
  },
  "required": [
    "format"
  ]
}
```

### 87. `export.animation`

Export the animation as GIF, APNG or MP4 (MP4 requires a host video exporter).

```json
{
  "type": "object",
  "properties": {
    "format": {
      "type": "string",
      "enum": [
        "gif",
        "apng",
        "mp4"
      ]
    },
    "path": {
      "type": "string"
    },
    "max_side": {
      "type": "integer"
    },
    "fps": {
      "type": "number"
    },
    "dither": {
      "type": "boolean"
    },
    "per_frame_palette": {
      "type": "boolean"
    },
    "transparent": {
      "type": "boolean"
    }
  }
}
```

### 88. `export.timelapse`

Export the artwork's recorded time-lapse as GIF or APNG.

```json
{
  "type": "object",
  "properties": {
    "format": {
      "type": "string",
      "enum": [
        "gif",
        "apng"
      ]
    },
    "path": {
      "type": "string"
    },
    "max_side": {
      "type": "integer"
    },
    "fps": {
      "type": "number"
    },
    "dither": {
      "type": "boolean"
    },
    "transparent": {
      "type": "boolean"
    }
  }
}
```

### 89. `prefs.get`

Read app preferences, optionally for selected keys.

```json
{
  "type": "object",
  "properties": {
    "keys": {
      "type": "array",
      "items": {
        "type": "string"
      }
    }
  }
}
```

### 90. `prefs.set`

Set one or more app preferences.

```json
{
  "type": "object",
  "properties": {
    "key": {
      "type": "string"
    },
    "value": {},
    "values": {
      "type": "object"
    }
  }
}
```

### 91. `plugins.list`

List installed plugins with their id, name, version, enabled state, controls, actions and layer kinds.

```json
{
  "type": "object",
  "properties": {}
}
```

### 92. `plugins.enable`

Enable a plugin by id.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "string"
    }
  },
  "required": [
    "id"
  ]
}
```

### 93. `plugins.disable`

Disable a plugin by id.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "string"
    }
  },
  "required": [
    "id"
  ]
}
```

### 94. `plugins.get_controls`

Get plugin controls for a plugin id, or all plugins' controls.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "string"
    },
    "place": {
      "type": "string",
      "enum": [
        "card",
        "adjustments",
        "layer",
        "frame",
        "canvas",
        "pen",
        "layers"
      ]
    }
  }
}
```

### 95. `plugins.set_control`

Set a plugin control value: switch, slider, colour, texture, text (file/folder path), or clear.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "string"
    },
    "key": {
      "type": "string"
    },
    "kind": {
      "type": "string",
      "enum": [
        "switch",
        "slider",
        "colour",
        "texture",
        "text",
        "file",
        "folder",
        "clear"
      ]
    },
    "value": {}
  },
  "required": [
    "id",
    "key"
  ]
}
```

### 96. `batch.execute`

Execute several MCP tool calls atomically in order. On failure earlier steps are rolled back. Optionally captures a screenshot after the steps (or after step 'screenshot_after').

```json
{
  "type": "object",
  "properties": {
    "steps": {
      "type": "array",
      "minItems": 1,
      "items": {
        "type": "object",
        "properties": {
          "tool": {
            "type": "string"
          },
          "arguments": {
            "type": "object"
          }
        },
        "required": [
          "tool"
        ]
      }
    },
    "screenshot": {
      "oneOf": [
        {
          "type": "boolean"
        },
        {
          "type": "object",
          "properties": {
            "scope": {
              "type": "string",
              "enum": [
                "canvas",
                "full_ui"
              ]
            },
            "max_side": {
              "type": "integer"
            }
          }
        }
      ]
    },
    "atomic": {
      "type": "boolean",
      "description": "Roll back on failure (default true)"
    }
  },
  "required": [
    "steps"
  ]
}
```

