"""Generate the connected development contract and check fixture compatibility."""

import json
import sys
from pathlib import Path
from jsonschema import Draft202012Validator as Validator


def obj(**fields):
    return dict(
        type="object",
        properties=fields,
        required=list(fields),
        additionalProperties=False,
    )


def ref(name):
    return {"$ref": "#/components/schemas/" + name}


number = dict(type="integer", minimum=0, maximum=2**64 - 1)
version = {"const": 2}
identifier = dict(type="string", pattern="^[A-Za-z0-9_-]{1,64}$")
key = dict(enum=["DTW-SEA", "DTW-MSP"])
commands = [
    obj(
        version=version,
        id=identifier,
        kind={"const": "reserve"},
        key=key,
        seat=dict(type="string", pattern="^[0-9]{2}[A-Z]$"),
        price_version=dict(type="integer", minimum=0, maximum=4294967295),
        cents=number,
    )
]
for kind in ["checkout", "release"]:
    commands.append(
        obj(version=version, id=identifier, kind={"const": kind}, booking=number)
    )
examples = [
    dict(
        version=2,
        id="hold-1",
        kind="reserve",
        key="DTW-SEA",
        seat="12A",
        price_version=1,
        cents=18000,
    ),
    dict(version=2, id="buy-1", kind="checkout", booking=1),
    dict(version=2, id="return-1", kind="release", booking=1),
]
command = dict(oneOf=commands, examples=examples)
status = obj(
    hold=dict(enum=["HELD", "EXPIRED", "RELEASED", "CONSUMED", "AUTHORIZING", None]),
    order=dict(
        enum=[
            "PENDING_AUTH",
            "PENDING_CAPTURE",
            "PAYMENT_REVIEW",
            "CANCELLED",
            "CONFIRMED",
            None,
        ]
    ),
    pending=dict(enum=["Authorize", "Capture", "Void", None]),
)
booking = dict(
    version=version,
    booking=number,
    at=number,
    revision=number,
    status=status,
    until=number,
)
receipt = obj(**booking, id=identifier, outcome={"const": "accepted"})
reject = obj(
    version=version,
    id=identifier,
    outcome={"const": "rejected"},
    reason=dict(type="string"),
    at=number,
    revision=number,
)
errors = {
    "400": "Malformed input, version or header mismatch",
    "401": "Missing or invalid bearer",
    "403": "Forbidden scope",
    "404": "Unknown to caller. Reconcile with original ID only",
    "409": "Terminal ID conflict",
    "422": "Durable business rejection",
    "503": "Overloaded or unresolved. Look up intent before retrying",
}


def response(description, schema=None):
    return dict(
        description=description,
        **({"content": {"application/json": {"schema": ref(schema)}}} if schema else {})
    )


def route(name, schema, params=(), post=False, ws=False):
    op = dict(
        operationId=name,
        parameters=[
            dict(name=n, **{"in": loc}, required=loc == "path", schema=t)
            for n, loc, t in params
        ],
        responses={"101" if ws else "200": response(name, schema)},
    )
    if post:
        op.update(
            requestBody=dict(
                required=True, content={"application/json": {"schema": ref("Command")}}
            )
        )
    codes = {"400", "401", "403", "404", "503"}
    if post:
        codes.add("409")
    if schema == "Accepted":
        codes.add("422")
    op["responses"].update(
        {
            k: response(v, "Rejected" if k == "422" else None)
            for k, v in errors.items()
            if k in codes
        }
    )
    return {"post" if post else "get": op}


cursor = [("key", "path", key), ("epoch", "query", number), ("after", "query", number)]
seats = dict(type="array", uniqueItems=True, items=dict(type="string"))
feed_fields = dict(
    key=key,
    epoch=number,
    revision=number,
    price_version=number,
    unit_cents=number,
    manifest=obj(
        schema={"const": 1}, watermark=number, floor=number, seat_count=number
    ),
)
snapshot = obj(
    **feed_fields,
    kind={"const": "snapshot"},
    reason=dict(enum=["initial", "epoch", "ahead", "gap"]),
    available=seats
)
delta = obj(
    **feed_fields,
    kind={"const": "delta"},
    reason=dict(enum=["resume", "current"]),
    changes=dict(
        type="array",
        maxItems=8,
        items=obj(base=number, revision=number, available=seats),
    )
)
doc = dict(
    openapi="3.1.0",
    info=dict(
        title="Meridian connected checkout",
        version="2.0.0",
        description="Synthetic loopback host. Authority times use Unix milliseconds. Persist id before sending. Optional Idempotency-Key must equal id. Replay by caller and canonical typed body for 24h. Immutable intent and decision retained for journal lifetime. Reconcile current booking separately. Only CONFIRMED is final purchase success. Reauthenticate each subscription. Resume using epoch and after, replace on snapshot.",
    ),
    security=[{"bearer": []}],
    components=dict(
        securitySchemes=dict(bearer=dict(type="http", scheme="bearer")),
        schemas=dict(
            Command=command,
            Accepted=receipt,
            Rejected=reject,
            Booking=obj(**booking),
            Feed=dict(oneOf=[snapshot, delta]),
        ),
    ),
    paths={
        "/v2/commands": route(
            "submit", "Accepted", [("Idempotency-Key", "header", identifier)], True
        ),
        "/v2/commands/{id}": route("lookup", "Accepted", [("id", "path", identifier)]),
        "/v2/bookings/{booking}": route(
            "readBooking", "Booking", [("booking", "path", number)]
        ),
        "/v2/feed/{key}": route("snapshotOrDelta", "Feed", cursor),
        "/v2/stream/{key}": route("subscribe", None, cursor, ws=True),
    },
)
if __name__ == "__main__":
    path = Path("contracts/connected-v2.json")
    rendered = json.dumps(doc, indent=2) + "\n"
    if "--generate" in sys.argv:
        path.write_text(rendered)
    assert path.read_text() == rendered
    for schema in doc["components"]["schemas"].values():
        Validator.check_schema(schema)
    for valid in examples:
        validator = Validator(command)
        validator.validate(valid)
        for patch in [
            dict(version=1),
            dict(version=3),
            dict(id=""),
            dict(id="a/b"),
            dict(at=0),
            dict(kind="Timer"),
        ]:
            assert not validator.is_valid(valid | patch)
    assert not validator.is_valid(dict(offerId="old", passengers=[0]))
    print(
        "v2 examples, unsupported versions, archived shape and generated contract checked"
    )
