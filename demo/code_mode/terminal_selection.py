"""Render a bounded model selection from records actually seen by the controller."""

MAX_SELECTION_ROWS = 128
MAX_ID_BYTES = 128
SELECTION_SCHEMA = {"type": "object", "additionalProperties": False, "required": ["ids"],
                    "properties": {"ids": {"type": "array", "maxItems": MAX_SELECTION_ROWS,
                                           "items": {"type": "string"}}}}


def render_selection(proposal, rows, *, mode, failed):
    if mode not in {"unique", "projection"} or type(failed) is not bool:
        raise ValueError("invalid observed selection state")
    if not isinstance(proposal, dict) or set(proposal) != {"ids"}:
        raise ValueError("invalid selection response")
    ids = proposal["ids"]
    if (not isinstance(ids, list) or len(ids) > MAX_SELECTION_ROWS
            or any(not isinstance(id_, str) or not 1 <= len(id_.encode()) <= MAX_ID_BYTES
                   for id_ in ids)
            or len(ids) != len(set(ids))):
        raise ValueError("invalid selected IDs")
    if not isinstance(rows, list) or len(rows) > MAX_SELECTION_ROWS:
        raise ValueError("observed selection rows exceed bounds")
    if failed:
        if ids or rows:
            raise ValueError("partial selection after upstream failure")
        return {"status": "unavailable", "records": []}
    observed = {}
    for row in rows:
        id_, slides = row["id"], row["slides"]
        if (not isinstance(id_, str) or not 1 <= len(id_.encode()) <= MAX_ID_BYTES
                or id_ in observed or type(slides) is not int):
            raise ValueError("invalid observed selection row")
        observed[id_] = {"id": id_, "slides": slides}
    if any(id_ not in observed for id_ in ids):
        raise ValueError("selected ID was not observed")
    if mode == "unique" and len(ids) != 1:
        return {"status": "ambiguous" if ids else "missing", "records": []}
    return {"status": "ok", "records": [observed[id_] for id_ in ids]}
