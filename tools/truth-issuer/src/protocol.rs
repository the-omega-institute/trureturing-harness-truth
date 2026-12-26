#[cfg(not(verus_keep_ghost))]
pub(crate) use codec::*;

#[cfg(not(verus_keep_ghost))]
mod codec {
    use crate::*;
    // verus-boundary 1cd551495d58c16b05d29c33f18f941a45f468950cd938906cc3b1b88506daf9 Write a framed request, close the pipe and reap the process, inheriting diagnostics.
    pub fn pipe(
        cmd: &mut Command,
        output: Stdio,
        send: impl FnOnce(&mut dyn Write) -> Result<()>,
    ) -> Result<Vec<u8>> {
        // Every writer reads the complete framed input before returning its response.
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(output)
            .stderr(Stdio::inherit())
            .spawn()?;
        let sent = match child.stdin.take() {
            Some(mut stdin) => send(&mut stdin),
            None => Err("missing input pipe".into()),
        };
        let result = child.wait_with_output()?;
        if !result.status.success() {
            return Err(format!("writer failed: {}", result.status).into());
        }
        sent?;
        Ok(result.stdout)
    }
    // verus-boundary 26098a43968f4ab4cd6c91b16c3e9faa329c50571344d77e21842e45fabfda82 Pass the operation and request bytes to the selected executable.
    pub fn request(writer: &Path, op: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        pipe(Command::new(writer).arg(op), Stdio::piped(), |w| {
            Ok(w.write_all(bytes)?)
        })
    }
    // verus-boundary b01c5be94ed23e570a9804a1df02ed552470579a5d4a68838b60a47a86d7c3f5 Decode the native response against the SHA-256 of its serialized request.
    pub fn project(writer: &Path, op: &str, input: &Value) -> Result<Value> {
        let bytes = serde_json::to_vec(input)?;
        let response: Value = serde_json::from_slice(&request(writer, op, &bytes)?)?;
        ensure(
            response["request"] == hex(&bytes),
            "writer returned a different projection",
        )?;
        Ok(response)
    }
    // verus-boundary 1798f8104f7fddc718bca8f83beaa256bd393a0d7b8698aa2c0bbd09de774131 Borrow a JSON array from a protocol object.
    pub fn array(value: &Value) -> Result<&[Value]> {
        value
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| "invalid array".into())
    }
    // verus-boundary edee39d8be1725ff1ea71e17eb7bab1fb8408c5b028754bf2d34c921b373c5f1 Borrow a JSON string from a protocol object.
    pub fn string(value: &Value) -> Result<&str> {
        value.as_str().ok_or_else(|| "invalid string".into())
    }
}
