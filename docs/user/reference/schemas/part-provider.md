# Part provider schema, version 1

A part provider is an HTTP service that you run or choose, and that ticad searches for parts. ticad has none built in. This page is all a service has to implement.

The smallest useful service answers one request, `POST <base>/v1/search`, with a manufacturer and a part number for each part. Everything else is optional.

## Conventions

- `<base>` is the address you configure. All paths below are relative to it. The `v1` in the paths is the schema version; a change that would break an existing service gets a new one.
- Requests and replies are JSON in UTF-8 (`Content-Type: application/json`), except file downloads.
- If you configure a token, requests to the address at `<base>` carry `Authorization: Bearer <token>`.
- In a reply, an absent field and `null` mean the same, and unknown fields are ignored.
- `200` is success. `404` for a part means there is no such part. A service that limits requests answers `429`, with `Retry-After` in seconds.
- Money is an object with an `amount`, a decimal **string** such as `"0.0125"` (never a JSON number: no sign, no exponent, trailing zeros after the point not significant; without them at most 18 digits after the point and 19 digits in all, not counting leading zeros), and a `currency`, three capital letters (ISO 4217).

## Capabilities

`GET <base>/v1/capabilities` says what the service can do. The request is optional: a service that answers `404` can only search. Every field is optional and means "no" when absent.

```json capabilities
{
  "parametric_search": true,
  "part_detail": true,
  "lifecycle": true,
  "offers": true,
  "footprints": true,
  "models": true,
  "max_page_size": 50
}
```

| Field | Meaning |
|---|---|
| `parametric_search` | search honours `parameters` |
| `part_detail` | `GET <base>/v1/parts/{id}` works |
| `lifecycle`, `offers`, `footprints`, `models` | parts may carry these |
| `max_page_size` | the most parts one search returns |

## Search

`POST <base>/v1/search` with this body:

```json search-request
{
  "text": "chip resistor",
  "parameters": [{ "name": "resistance", "value": "10", "unit": "kΩ" }],
  "offset": 0,
  "limit": 20
}
```

| Field | Meaning |
|---|---|
| `text` | free text: part number, manufacturer or words of the description; may be empty |
| `parameters` | values every result must have; absent when there are none |
| `offset` | how many matches to skip |
| `limit` | the most parts wanted; absent leaves it to the service |

The reply has the matching `parts`, each a part object as below, and optionally `total`, the number of matches in all pages together. Return matches in the same order every time, so that paging with `offset` is stable.

```json search-response
{
  "parts": [
    { "manufacturer": "Example Maker", "part_number": "EM-R0603-10K", "id": "1001" },
    { "manufacturer": "Example Maker", "part_number": "EM-R0805-10K" }
  ],
  "total": 2
}
```

## Part detail

`GET <base>/v1/parts/{id}`, where `{id}` is a part's `id`, percent-encoded as one path segment. The reply is one part object.

```json part
{
  "manufacturer": "Example Maker",
  "part_number": "EM-R0603-10K",
  "id": "1001",
  "description": "Chip resistor 10 kΩ 1 % 0603",
  "parameters": [
    { "name": "resistance", "value": "10", "unit": "kΩ" },
    { "name": "package", "value": "0603" }
  ],
  "lifecycle": "active",
  "offers": [
    {
      "distributor": "Example Distributor",
      "stock": 12000,
      "price_breaks": [
        { "quantity": 1, "unit_price": { "amount": "0.02", "currency": "EUR" } },
        { "quantity": 1000, "unit_price": { "amount": "0.0042", "currency": "EUR" } }
      ],
      "lead_time_days": 14
    }
  ],
  "datasheet": "https://parts.example.com/datasheets/em-r0603.pdf",
  "footprints": [
    {
      "url": "v1/files/r0603.kicad_mod",
      "file_name": "R_0603.kicad_mod",
      "sha256": "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
    }
  ],
  "models": [
    {
      "url": "v1/files/r0603.step",
      "file_name": "R_0603.step",
      "sha256": "60303ae22b998861bce3b28f33eec1be758a213c86c93c076dbe9f558c11c752"
    }
  ]
}
```

### Part fields

Only `manufacturer` and `part_number` are required.

| Field | Type | Meaning |
|---|---|---|
| `manufacturer` | string | required |
| `part_number` | string | required: the manufacturer's part number |
| `id` | string | the service's own identifier, for part detail |
| `description` | string | one line |
| `parameters` | array | each has a `name` and a `value` (strings), and optionally a `unit` |
| `lifecycle` | string | `preview`, `active`, `not_recommended`, `last_time_buy`, `obsolete` or `unknown`; anything else reads as `unknown` |
| `offers` | array | see below |
| `datasheet` | string | address of the data sheet |
| `footprints`, `models` | array | footprint files and 3D model files, see [File download](#file-download) |

An offer has, all optional: `distributor` (string), `stock` (pieces, a whole number), `price_breaks` (each needs a `quantity` and a `unit_price`, the price of one piece when at least that many are bought) and `lead_time_days` (a whole number).

ticad adds two fields to the records it keeps, `provider` (the name you gave the provider) and `fetched_at` (seconds since 1970-01-01 UTC). A service does not send them; if it does, ticad replaces them.

## File download

Each entry of `footprints` and `models` has a `url` (required), and optionally a `file_name` and a `sha256`. `GET` on the `url` returns the file's bytes. A relative `url` is relative to `<base>`. `sha256` is the SHA-256 of those bytes in lower-case hexadecimal; when it is present, a file that does not match it is to be rejected.
