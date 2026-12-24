# RustFS 兼容性测试记录

测试日期：2026-12-24

## 测试环境

| 组件 | 版本 / 配置 |
| --- | --- |
| Rust | 1.100.1（容器 `cloudfile-rust`） |
| `aws-sdk-s3` | 1.167.0，`behavior-version-latest` |
| RustFS | `rustfs/rustfs:1.1.0` |
| 存储 endpoint | `http://rustfs:9000`，path-style，`us-east-1` |
| 校验算法 | `CRC64NVME`，`ChecksumType::FullObject` |
| RustFS CORS | `RUSTFS_CORS_ALLOWED_ORIGINS=http://localhost:5173,http://127.0.0.1:5173` |

运行方式：

```bash
make COMPOSE="sudo docker compose" rust-compat
```

对应测试：`crates/cloudfile-storage/tests/rustfs.rs`（存储适配层）、`crates/cloudfile/tests/upload.rs`（中转/直传上传 API 流式链路）与 `crates/cloudfile/tests/download.rs`（代理/预签名下载 API 链路）。

## 已验证项目

| 项目 | 用例 | 结果 |
| --- | --- | --- |
| >16 MiB 单次 `PutObject` | 20 MiB + 123 字节，带 CRC64NVME | 通过：返回值、HEAD 与完整对象校验一致；GET 内容一致 |
| Range 读取 | 跨 16 MiB 边界的 4096 字节区间 | 通过：与源数据对应区间一致 |
| 全量 GET | 单次上传对象 | 通过 |
| Multipart 创建与上传 | 3 分片：5 MiB + 5 MiB + 1 MiB + 333 字节 | 通过 |
| 分片校验和 | `UploadPart` CRC64NVME 与 `ListParts` 返回的校验和、大小 | 通过 |
| 完整对象校验和 | `CompleteMultipartUpload` 提交整对象 CRC64NVME 与对象大小 | 通过：Complete 返回、HEAD 和 GET 内容一致，`ChecksumType=FULL_OBJECT` |
| 预签名 PUT | 2 MiB + 77 字节，curl 直传 | 通过 |
| 预签名 GET | 下载预签名 PUT 上传的对象 | 通过：状态 200，内容一致 |
| 预签名 UploadPart | 5 MiB 分片 | 通过：请求必须携带并签名 `x-amz-checksum-crc64nvme`；ListParts 返回相同校验和与大小 |
| CORS 预检 | `OPTIONS` 携带 `Origin: http://localhost:5173`、`Access-Control-Request-Method: PUT` 与校验和请求头 | 通过：返回允许的 `Access-Control-Allow-Origin` 与 `Access-Control-Allow-Headers: *` |
| `AbortMultipartUpload` | 中止后再次 `ListParts` | 通过：返回错误，upload 不可再列出 |
| `DeleteObject` 与 404 | 删除后 `HeadObject` | 通过：映射为 `StorageError::NotFound` |
| 中转流式 PutObject / UploadPart | 上传 API 集成测试：11 字节单次上传、17 MiB（16 MiB + 1 MiB）分片上传 | 通过：请求体经背压通道流式转发，无需整文件缓冲；完整对象 CRC64NVME、大小与 GET 内容一致 |
| 直传预签名 PutObject | 上传 API 集成测试：带/不带 CRC64NVME 头的单次预签名 PUT | 通过：带校验和时签名头强制校验，服务端完成阶段校验大小并提交元数据 |
| 直传预签名 UploadPart + Complete | 上传 API 集成测试：17 MiB（16 MiB + 1 MiB）分片直传、ListParts 续传与 Complete | 通过：分片校验和头参与签名，ListParts 可查询已传分片，完成阶段完整对象 CRC64NVME 与内容一致 |
| 代理流式 GET 与 Range | 下载 API 集成测试：全量、单区间、开放区间、后缀区间与 416/404/零字节 | 通过：流式响应、`Content-Range`/`Content-Length`/`Content-Disposition` 正确，缺失对象映射 404 |
| 预签名 GET 响应头覆盖 | 下载 API 集成测试：curl 直连带 `response-content-disposition` 与 `response-content-type` 的预签名 URL | 通过：状态 200，内容一致，原始文件名与内容类型响应头生效 |

## 关键结论

1. **RustFS 1.1.0 满足阶段 0 当前兼容性门槛**：>16 MiB PutObject、Multipart、CRC64NVME 完整对象校验、预签名、Range、CORS、HEAD/404 与 Abort 均可用。
2. **保留 `CRC64NVME` 作为默认算法**，当前测试未触发回退到 `CRC32C` 或 `SHA-256` 的需求；适配层仍保留算法切换能力。
3. **预签名 UploadPart 必须把分片校验值纳入签名**：创建 multipart 时声明了 `CRC64NVME`，RustFS 会要求每个分片发送 `x-amz-checksum-crc64nvme`。服务端签发 UploadPart 预签名 URL 前需要由客户端/上传管理器计算并提交分片校验值，适配器将其加入签名请求头。浏览器端 CRC64NVME 计算（例如 WASM 辅助模块）属于后续 Web 上传管理器实现项。
4. 之前关注的 `aws-sdk-go-v2` >16 MiB 回归属于 Go SDK 路线，不影响当前 Rust `aws-sdk-s3` 实现；当前默认固定 RustFS 1.1.0。
