/// 只有严格更新的请求才执行失效。
pub fn should_service(request: u64, seen: u64) -> bool {
    request > seen
}

/// 单个目标的确认只接受不旧于所发 ticket 的代次。
pub fn acked(ticket: u64, ack: u64) -> bool {
    ack >= ticket
}

/// 全部目标确认才算完成；空目标集不算完成。
pub fn ticket_complete(ticket: u64, acks: &[u64]) -> bool {
    !acks.is_empty() && acks.iter().all(|ack| acked(ticket, *ack))
}
