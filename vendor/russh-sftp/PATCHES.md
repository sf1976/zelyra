# Local patches

This vendored `russh-sftp` 4.0.0 source adds
`client::SftpSession::read_dir_bounded` in `src/client/session.rs`. The upstream
`read_dir` collects every response before returning; the added method caps
retained entries, closes the remote handle on overflow, and returns a bounded
error. Zelyra uses this method for tenant-scoped listing. Keep the patch small
and re-evaluate it when upgrading `russh-sftp`; upstream source is available at
https://github.com/AspectUnk/russh-sftp.
