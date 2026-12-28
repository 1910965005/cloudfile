proxy_pass http://api:8080;
proxy_http_version 1.1;
proxy_set_header Host $host;
proxy_set_header X-Real-IP $remote_addr;
proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
proxy_set_header X-Forwarded-Proto $scheme;
proxy_request_buffering off;
# Keep responses rate-limitable with bounded memory and no temp-file buffering.
# SSE locations explicitly disable response buffering.
proxy_buffers 8 16k;
proxy_max_temp_file_size 0;
proxy_read_timeout 300s;
proxy_send_timeout 300s;
# Pass upstream API 429 responses (including Retry-After) through unchanged.
proxy_intercept_errors off;
