#!/usr/bin/env python3
"""Per-operation protocol probe of sangdb's S3 face (Rivet fork task s3, follow-up to RESULT.md).

RESULT.md section 6's "sangdb face" column was a SOURCE READING for every row except ListBuckets,
because the aws-sdk harness dies on its first call and never reaches the other six operations. This
probe sends one raw, SigV4-shaped request per operation straight at the face and records exactly
what comes back -- status, every response header, and the body -- so that column becomes measured.

It sends the same wire shape `aws-sdk-s3` 1.152.0 was observed to send (see RESULT.md section 4):
path-style, `?x-id=<Op>`, `x-amz-content-sha256`, `x-amz-sdk-checksum-algorithm: CRC32`,
`x-amz-checksum-crc32`, and `x-amz-checksum-mode: ENABLED` on GetObject. It does not sign: the bare
`router` has no auth gate, so a signature would change nothing.

Usage: face_op_probe.py <host:port>
"""
import http.client
import json
import sys

KEY = "probe-key"
BODY = b"s3-task-probe-payload" * 100  # ~2.2 KB; size is irrelevant to the protocol questions
PART = b"part-payload" * 100
XML_MPU = (
    b'<CompleteMultipartUpload xmlns="http://s3.amazonaws.com/doc/2006-03-01/">'
    b"<Part><ETag>&quot;d41d8cd98f00b204e9800998ecf8427e&quot;</ETag>"
    b"<PartNumber>1</PartNumber></Part></CompleteMultipartUpload>"
)


def req(host, port, method, path, body=b"", extra=None, label=""):
    headers = {
        "host": f"{host}:{port}",
        "x-amz-date": "20261004T000000Z",
        "x-amz-content-sha256": "UNSIGNED-E3B0C44298FC1C149AFBF4C8996FBFB27AE41E4649B934CA495991B7852B855",
        "x-amz-user-agent": "aws-sdk-rust/1.6.0 ua/2.1 api/s3/1.152.0 os/linux lang/rust/1.97.0",
        "authorization": (
            "AWS4-HMAC-SHA256 Credential=probe/20261004/us-east-1/s3/aws4_request, "
            "SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=PROBE"
        ),
    }
    if body:
        headers["content-type"] = "application/octet-stream"
        headers["content-length"] = str(len(body))
        headers["x-amz-sdk-checksum-algorithm"] = "CRC32"
        headers["x-amz-checksum-crc32"] = "AAAAAA=="
    headers.update(extra or {})

    conn = http.client.HTTPConnection(host, port, timeout=120)
    try:
        conn.request(method, path, body=body, headers=headers)
        r = conn.getresponse()
        data = r.read()
        return {
            "label": label,
            "request": f"{method} {path}",
            "request_headers": sorted(headers),
            "status": r.status,
            "reason": r.reason,
            "response_headers": [[k, v] for k, v in r.getheaders()],
            "response_body_len": len(data),
            "response_body_head": data[:300].decode("utf-8", "replace"),
        }
    except Exception as e:  # noqa: BLE001 - the failure IS the datum
        return {"label": label, "request": f"{method} {path}", "error": repr(e)}
    finally:
        conn.close()


def main():
    host, port = sys.argv[1].split(":")
    port = int(port)
    out = []
    # ListBuckets -- the call the harness dies on.
    out.append(req(host, port, "GET", "/?x-id=ListBuckets", label="ListBuckets"))
    # CreateBucket -- exactly the trailing-slash form the SDK sends.
    out.append(req(host, port, "PUT", "/probe-bucket/", label="CreateBucket"))
    out.append(req(host, port, "PUT", "/probe-bucket", label="CreateBucket (no trailing slash)"))
    # PutObject, then the three read paths against the object it wrote.
    out.append(req(host, port, "PUT", f"/probe-bucket/{KEY}?x-id=PutObject", BODY,
                   label="PutObject"))
    out.append(req(host, port, "GET", f"/probe-bucket/{KEY}?x-id=GetObject", label="GetObject (hit)"))
    out.append(req(host, port, "GET", "/probe-bucket/absent-key?x-id=GetObject",
                   label="GetObject (MISS -- the error path)"))
    out.append(req(host, port, "HEAD", f"/probe-bucket/{KEY}?x-id=HeadObject", label="HeadObject"))
    out.append(req(host, port, "GET", "/probe-bucket/?x-id=ListObjectsV2",
                   extra={"x-amz-checksum-mode": "ENABLED"}, label="ListObjectsV2"))
    out.append(req(host, port, "GET", "/probe-bucket", label="ListObjects (face's NDJSON route)"))
    # Multipart: the three calls, in order.
    out.append(req(host, port, "POST", f"/probe-bucket/mkey?uploads", label="CreateMultipartUpload"))
    out.append(req(host, port, "PUT",
                   f"/probe-bucket/mkey?x-id=UploadPart&partNumber=1&uploadId=probe-upload-id",
                   PART, label="UploadPart"))
    out.append(req(host, port, "POST", f"/probe-bucket/mkey?uploadId=probe-upload-id", XML_MPU,
                   {"content-type": "application/xml"}, "CompleteMultipartUpload"))
    # DeleteObject last, so it cannot disturb the reads above.
    out.append(req(host, port, "DELETE", f"/probe-bucket/{KEY}?x-id=DeleteObject",
                   label="DeleteObject"))
    out.append(req(host, port, "DELETE", "/probe-bucket/never-existed?x-id=DeleteObject",
                   label="DeleteObject (absent key)"))

    for rec in out:
        print(json.dumps(rec))
    with open("/root/rivet-s3/logs/face-op-probe.jsonl", "w") as f:
        for rec in out:
            f.write(json.dumps(rec) + "\n")


if __name__ == "__main__":
    main()