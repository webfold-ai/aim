#!/usr/bin/env python3
"""S3 request recorder (Rivet fork task s3).

NOT an S3 implementation for benchmarking -- a *protocol probe*. It answers every request the
`aws-sdk-s3` sends with a minimal well-formed S3 reply, so the `s3chaos` harness runs its full
protocol dance (ListBuckets -> CreateBucket -> PutObject/GetObject/DeleteObject/
CreateMultipartUpload/UploadPart/CompleteMultipartUpload) and every request that actually goes on
the wire is appended to a JSONL file.

Purpose: turn the "what would the SDK send vs. what does sangdb-core's face answer" gap matrix
from a source reading into a measured one. The replies here are deliberately minimal/canonical
S3; they are NOT sangdb's answers.

Usage: s3_request_recorder.py <port> <jsonl-out>
"""
import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

OUT = None
PORT = None

LIST_BUCKETS = (
    b'<?xml version="1.0" encoding="UTF-8"?>'
    b'<ListAllMyBucketsResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">'
    b"<Owner><ID>recorder</ID><DisplayName>recorder</DisplayName></Owner>"
    b"<Buckets>" + (
        b""
        if os.environ.get("S3_RECORDER_EMPTY_BUCKETS")
        else b"<Bucket><Name>workload-bucket</Name>"
        b"<CreationDate>2026-01-01T00:00:00.000Z</CreationDate></Bucket>"
    ) + b"</Buckets>"
    b"</ListAllMyBucketsResult>"
)

NO_SUCH_KEY = (
    b'<?xml version="1.0" encoding="UTF-8"?>'
    b"<Error><Code>NoSuchKey</Code><Message>The specified key does not exist.</Message>"
    b"<Key>k</Key><BucketName>workload-bucket</BucketName>"
    b"<RequestId>recorder</RequestId><HostId>recorder</HostId></Error>"
)

INIT_MPU = (
    b'<?xml version="1.0" encoding="UTF-8"?>'
    b'<InitiateMultipartUploadResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">'
    b"<Bucket>workload-bucket</Bucket><Key>k</Key><UploadId>recorder-upload-id</UploadId>"
    b"</InitiateMultipartUploadResult>"
)

COMPLETE_MPU = (
    b'<?xml version="1.0" encoding="UTF-8"?>'
    b'<CompleteMultipartUploadResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">'
    b"<Location>http://127.0.0.1/</Location><Bucket>workload-bucket</Bucket><Key>k</Key>"
    b'<ETag>&quot;d41d8cd98f00b204e9800998ecf8427e-2&quot;</ETag>'
    b"</CompleteMultipartUploadResult>"
)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "s3-request-recorder/1"

    def log_message(self, fmt, *args):  # silence stderr spam
        pass

    def _record(self, method):
        length = int(self.headers.get("content-length") or 0)
        body_head = b""
        if length:
            body_head = self.rfile.read(length)[:400]
        rec = {
            "ts": round(time.time(), 3),
            "method": method,
            "raw_path": self.path,
            "headers": {k: v for k, v in self.headers.items()},
            "body_len": length,
            "body_head": body_head.decode("utf-8", "replace"),
        }
        with open(OUT, "a") as f:
            f.write(json.dumps(rec) + "\n")
        return rec

    def _send(self, code, body=b"", ctype="application/xml", extra=None):
        self.send_response(code)
        self.send_header("content-type", ctype)
        self.send_header("content-length", str(len(body)))
        self.send_header("x-amz-request-id", "recorder")
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        if body:
            self.wfile.write(body)

    def do_GET(self):
        self._record("GET")
        if self.path in ("/", "", "/") or "ListBuckets" in self.path:
            return self._send(200, LIST_BUCKETS)
        # GetObject on an unknown key
        return self._send(404, NO_SUCH_KEY)

    do_HEAD = do_GET

    def do_PUT(self):
        self._record("PUT")
        if self.path == "/workload-bucket":
            # CreateBucket
            return self._send(
                200, b"", extra={"location": "/workload-bucket"}
            )
        if "partNumber=" in self.path:
            # UploadPart
            return self._send(200, b"", extra={"etag": '"d41d8cd98f00b204e9800998ecf8427e"'})
        # PutObject
        return self._send(200, b"", extra={"etag": '"d41d8cd98f00b204e9800998ecf8427e"'})

    def do_DELETE(self):
        self._record("DELETE")
        return self._send(204)

    def do_POST(self):
        rec = self._record("POST")
        if "uploads" in self.path:
            return self._send(200, INIT_MPU)
        if "uploadId=" in self.path:
            return self._send(200, COMPLETE_MPU)
        return self._send(200, b"", extra={"etag": '"d41d8cd98f00b204e9800998ecf8427e"'})


if __name__ == "__main__":
    PORT = int(sys.argv[1])
    OUT = sys.argv[2]
    open(OUT, "w").close()
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()