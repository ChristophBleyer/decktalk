FROM golang:1.25-bookworm AS build
WORKDIR /src
COPY go.mod go.sum ./
RUN go mod download
COPY *.go schema.sql ./
RUN go test ./... && CGO_ENABLED=0 go build -trimpath -o /bridge .

FROM python:3.12-slim-bookworm
WORKDIR /app
RUN pip install --no-cache-dir anki==26.11 && mkdir -p /data && chown 10001:10001 /data
COPY --from=build /bridge /app/bridge
COPY cloud/worker.py /app/worker.py
ENV HOME=/data
USER 10001:10001
CMD ["/app/bridge","-cloud"]
