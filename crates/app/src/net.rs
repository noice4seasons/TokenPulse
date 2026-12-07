use std::{collections::HashSet, ffi::c_void, ptr, sync::mpsc, time::{Duration, Instant}};
use windows::{core::PCWSTR, Win32::Networking::WinHttp::*};

#[derive(Clone, Copy)]
pub struct FetchPolicy {
    pub allowed_hosts: &'static [&'static str],
    pub max_bytes: usize,
    pub max_redirects: u8,
    pub timeout_ms: u32,
    pub user_agent: &'static str,
    pub accept: Option<&'static str>,
}

pub fn parse_and_validate_https_url(url: &str, allowed_hosts: &[&str]) -> Result<(String, String), String> {
    if url.chars().any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '\\'|'#')) {
        return Err("invalid URL character".into());
    }
    let rest = url.strip_prefix("https://").ok_or("HTTPS required")?;
    let end = rest.find(['/','?']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority.strip_suffix(":443").unwrap_or(authority).to_ascii_lowercase();
    if host.is_empty() || !host.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte,b'-'|b'.')) || !allowed_hosts.contains(&host.as_str()) {
        return Err("host or port not allowed".into());
    }
    let target = &rest[end..];
    Ok((host, if target.starts_with('/') {target.into()} else {format!("/{target}")}))
}

type Target = (String, String);

fn redirect(current: &Target, location: &str, hosts: &[&str], seen: &mut HashSet<Target>) -> Result<Target,String> {
    let (host, target) = current;
    let path = target.split('?').next().unwrap_or("/");
    let url = if location.starts_with("https://") { location.into() }
    else if location.starts_with("//") { format!("https:{location}") }
    else if location.starts_with('/') { format!("https://{host}{location}") }
    else if location.starts_with('?') { format!("https://{host}{path}{location}") }
    else {
        if location.is_empty() || location.split(['/', '?']).next().unwrap_or("").contains(':') {return Err("invalid redirect scheme or target".into());}
        let directory = path.rsplit_once('/').map_or("", |(dir,_)| dir);
        format!("https://{host}{directory}/{location}")
    };
    let (host, target) = parse_and_validate_https_url(&url,hosts)?;
    let (path,query) = target.split_at(target.find('?').unwrap_or(target.len()));
    let mut segments = Vec::new();
    for segment in path[1..].split('/') {
        match segment { "." => (), ".." => {segments.pop();}, other => segments.push(other) }
    }
    if path.ends_with("/.") || path.ends_with("/..") {segments.push("");}
    let next = (host,format!("/{}{query}", segments.join("/")));
    if !seen.insert(next.clone()) {return Err("redirect loop".into());}
    Ok(next)
}

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> Result<Self,String> {
        if raw.is_null() {Err(std::io::Error::last_os_error().to_string())} else {Ok(Self(raw))}
    }
    fn option(&self, key:u32, value:u32) -> Result<(),String> {
        unsafe {WinHttpSetOption(Some(self.0),key,Some(&value.to_ne_bytes()))}.map_err(|err|err.to_string())
    }
    fn timeout(&self, deadline:Instant) -> Result<(),String> {
        let left = deadline.checked_duration_since(Instant::now()).ok_or("GET deadline exceeded")?;
        let ms = left.as_millis().clamp(1,i32::MAX as u128) as i32;
        unsafe {WinHttpSetTimeouts(self.0,ms,ms,ms,ms)}.map_err(|err|err.to_string())
    }
    fn header(&self, key:u32, buffer:*mut c_void, bytes:&mut u32) -> Result<(),String> {
        unsafe {WinHttpQueryHeaders(self.0,key,PCWSTR::null(),Some(buffer),bytes,ptr::null_mut())}.map_err(|err|err.to_string())
    }
}
impl Drop for Handle {fn drop(&mut self) {let _ = unsafe {WinHttpCloseHandle(self.0)};}}

fn wide(text:&str)->Vec<u16>{ text.encode_utf16().chain(Some(0)).collect() }

pub fn https_get(url:&str,policy:&FetchPolicy)->Result<Vec<u8>,String>{
    let deadline = Instant::now()+Duration::from_millis(u64::from(policy.timeout_ms));
    let initial = parse_and_validate_https_url(url,policy.allowed_hosts)?;
    if policy.timeout_ms == 0 || [Some(policy.user_agent),policy.accept].into_iter().flatten().any(|value| value.is_empty() || !value.bytes().all(|byte| (32..127).contains(&byte))) {return Err("invalid GET policy".into());}
    let policy = *policy;
    let (sender,receiver) = mpsc::sync_channel(1);
    std::thread::Builder::new().name("tokenpulse-https".into()).spawn(move || {let _ = sender.send(get(initial,policy,deadline));}).map_err(|err|err.to_string())?;
    receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())).map_err(|err|format!("GET did not finish: {err}"))?
}

fn get(mut target:Target,policy:FetchPolicy,deadline:Instant)->Result<Vec<u8>,String>{
    request(&mut target,policy,deadline,"GET",None,&[],None)
}

pub fn webdav(path:&str,method:&str,headers:&str,data:&[u8],limit:usize,deadline:Instant)->Result<Vec<u8>,String> {
    let host="dav.jianguoyun.com";
    let hosts:&'static [&str]=&["dav.jianguoyun.com"];
    let mut target=parse_and_validate_https_url(&format!("https://{host}{path}"),hosts)?;
    let policy=FetchPolicy{allowed_hosts:hosts,max_bytes:limit,max_redirects:0,timeout_ms:15000,user_agent:"TokenPulse",accept:None};
    request(&mut target,policy,deadline,method,Some(headers),data,None)
}

// The only plaintext transport is this fixed loopback RPC. Never proxy or redirect its token.
pub fn local_quota(port: u16, token: &str) -> Option<Vec<u8>> {
    if port == 0 || token.is_empty() || token.len() > 512 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let mut target = ("127.0.0.1".into(),
        "/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary".into());
    let policy = FetchPolicy { allowed_hosts: &[], max_bytes: 64 * 1024, max_redirects: 0,
        timeout_ms: 2000, user_agent: "TokenPulse", accept: None };
    let headers = format!("Content-Type: application/json\r\nConnect-Protocol-Version: 1\r\nx-antigravity-csrf-token: {token}\r\n");
    request(&mut target, policy, Instant::now() + Duration::from_millis(policy.timeout_ms.into()),
        "POST", Some(&headers), b"{}", Some(port)).ok()
}

fn request(target:&mut Target,policy:FetchPolicy,deadline:Instant,method:&str,extra:Option<&str>,data:&[u8],local_port:Option<u16>)->Result<Vec<u8>,String>{
    let (access,port,flags) = match local_port {
        Some(p) if target.0 == "127.0.0.1" && policy.max_redirects == 0 => (WINHTTP_ACCESS_TYPE_NO_PROXY,p,WINHTTP_OPEN_REQUEST_FLAGS(0)),
        Some(_) => return Err("invalid local transport".into()),
        None => (WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,443,WINHTTP_FLAG_SECURE),
    };
    let agent = wide(policy.user_agent);
    let null = PCWSTR::null();
    let session = Handle::new(unsafe {WinHttpOpen(PCWSTR(agent.as_ptr()),access,null,null,0)})?;
    session.timeout(deadline)?;
    let headers = extra.map(str::to_owned).or_else(||policy.accept.map(|v|format!("Accept: {v}\r\n"))).map(|v|v.encode_utf16().collect::<Vec<_>>());
    let verb=wide(method);
    let len=u32::try_from(data.len()).map_err(|_|"HTTP body too large")?;
    let mut seen = HashSet::from([target.clone()]);
    for hops in 0..=policy.max_redirects {
        session.timeout(deadline)?;
        let host = wide(&target.0);
        let conn = Handle::new(unsafe {WinHttpConnect(session.0,PCWSTR(host.as_ptr()),port,0)})?;
        let path = wide(&target.1);
        let req = Handle::new(unsafe {WinHttpOpenRequest(conn.0,PCWSTR(verb.as_ptr()),PCWSTR(path.as_ptr()),null,null,ptr::null(),flags)})?;
        req.option(WINHTTP_OPTION_REDIRECT_POLICY,WINHTTP_OPTION_REDIRECT_POLICY_NEVER)?;
        req.option(WINHTTP_OPTION_DISABLE_FEATURE,WINHTTP_DISABLE_COOKIES|WINHTTP_DISABLE_AUTHENTICATION)?;
        req.option(WINHTTP_OPTION_AUTOLOGON_POLICY,WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH)?;
        req.timeout(deadline)?;
        unsafe {WinHttpSendRequest(req.0,headers.as_deref(),(!data.is_empty()).then_some(data.as_ptr().cast()),len,len,0)}.map_err(|err|err.to_string())?;
        req.timeout(deadline)?;
        unsafe {WinHttpReceiveResponse(req.0,ptr::null_mut())}.map_err(|err|err.to_string())?;
        let mut status = 0u32;
        req.header(WINHTTP_QUERY_STATUS_CODE|WINHTTP_QUERY_FLAG_NUMBER,ptr::addr_of_mut!(status).cast(),&mut 4)?;
        if matches!(status,301|302|303|307|308) && hops < policy.max_redirects {
            let mut location = vec![0u16;16384];
            let mut bytes = (location.len()*2) as u32;
            req.header(WINHTTP_QUERY_LOCATION,location.as_mut_ptr().cast(),&mut bytes)?;
            let value = String::from_utf16(&location[..bytes as usize/2]).map_err(|err|err.to_string())?;
            *target = redirect(target,&value,policy.allowed_hosts,&mut seen)?;
            continue;
        }
        let accepted=match method {"PROPFIND"=>status==207,"PUT"=>matches!(status,200|201|204),"MKCOL"=>status==201,_=>status==200};
        if !accepted {return Err(format!("HTTP {status}"));}
        let mut buffer = [0u8;16384];
        let mut body = Vec::new();
        loop {
            req.timeout(deadline)?;
            let left = policy.max_bytes-body.len();
            let size = buffer.len().min(left.saturating_add(1)) as u32;
            let mut count = 0;
            unsafe {WinHttpReadData(req.0,buffer.as_mut_ptr().cast(),size,&mut count)}.map_err(|err|err.to_string())?;
            if count == 0 {return Ok(body);}
            if count as usize > left {return Err("response exceeds size limit".into());}
            body.extend_from_slice(&buffer[..count as usize]);
        }
    }
    Err("too many redirects".into())
}

#[cfg(test)] mod tests {
    use super::*;
    const HOSTS:&[&str]=&["example.com"];
    #[test] fn exact_authority(){
        assert_eq!(parse_and_validate_https_url("https://EXAMPLE.com:443?q=A%2FB",HOSTS).unwrap(),("example.com".into(),"/?q=A%2FB".into()));
        for url in ["http://example.com", "https://example.com:80", "https://user@example.com", "https://example.com.evil", "https://example.com\\evil", "https://example.com/\r\n"] {assert!(parse_and_validate_https_url(url,HOSTS).is_err());}
    }
    #[test] fn redirects_checked_before_reuse(){
        let first=parse_and_validate_https_url("https://example.com/a/b",HOSTS).unwrap();
        let mut seen=HashSet::from([first.clone()]);
        let next=redirect(&first,"../c?sig=%2F",HOSTS,&mut seen).unwrap();
        assert_eq!(next.1,"/c?sig=%2F");
        for location in ["/a/b","//other.example/file","https://example.com@other.example","http://example.com","\\\\other.example"] {assert!(redirect(&next,location,HOSTS,&mut seen).is_err());}
    }
}
