use crate::net::{https_get, FetchPolicy};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs::{self, File, OpenOptions}, io::{Read, Write}, path::Path, sync::atomic::{AtomicU64, Ordering}};
use tokenpulse_core_domain::pricing::{parse_usd_per_token_pico,DynamicPriceRule,PriceRatesPico,PriceTierOverride,PricingCatalog};

pub const OPENROUTER_MODELS_URL: &str = "https://openrouter.ai/api/v1/models";
pub const PRICING_CACHE_TTL_MS: i64 = 12 * 3600 * 1000;
const CACHE:&str="pricing_cache.json";
const LIMIT: usize=4*1024*1024;
static TEMP_ID:AtomicU64=AtomicU64::new(0);

pub fn load_cached_catalog(data_dir:&Path)->Option<PricingCatalog>{
    let file=File::open(data_dir.join(CACHE)).ok()?;
    if file.metadata().ok()?.len()>LIMIT as u64{return None;}
    let mut bytes=Vec::new();
    file.take(LIMIT as u64+1).read_to_end(&mut bytes).ok()?;
    if bytes.len()>LIMIT{return None;}
    let catalog:PricingCatalog=serde_json::from_slice(&bytes).ok()?;
    (!catalog.rules.is_empty()).then_some(catalog)
}

pub fn is_cache_fresh(catalog:&PricingCatalog,now_ms:i64)->bool{
    now_ms.checked_sub(catalog.fetched_at_ms).is_some_and(|age|(0..PRICING_CACHE_TTL_MS).contains(&age))
}

fn rates(pricing:&Value)->Option<PriceRatesPico>{
    let rate=|key:&str| parse_usd_per_token_pico(pricing.get(key)?.as_str()?);
    Some(PriceRatesPico{input:rate("prompt")?,output:rate("completion")?,cache_read:rate("input_cache_read"),cache_write:rate("input_cache_write")})
}

fn digest(value:&impl Serialize)->Result<String,String>{
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(value).map_err(|err|err.to_string())?)))
}

pub fn parse_openrouter_models_json(raw:&[u8], fetched_at_ms:i64)->Result<PricingCatalog,String>{
    let root:Value=serde_json::from_slice(raw).map_err(|err|err.to_string())?;
    let mut rules=Vec::new();
    for entry in root["data"].as_array().ok_or("expected a data array")? {
        let Some(id)=entry["id"].as_str() else {continue};
        if id.is_empty() || id.contains(':') {continue;}
        let catalog_id=id.to_ascii_lowercase();
        let model=catalog_id.split_once('/').map_or(catalog_id.as_str(),|(_,name)|name).to_owned();
        let pricing=&entry["pricing"];
        let Some(base)=rates(pricing) else {continue};
        if model.is_empty(){continue;}
        let mut overrides:Vec<_>=pricing["overrides"].as_array().into_iter().flatten().filter_map(|tier|Some(PriceTierOverride{min_prompt_tokens:tier["min_prompt_tokens"].as_u64()?,rates:rates(tier)?})).collect();
        overrides.sort_by_key(|tier|tier.min_prompt_tokens);
        if overrides.windows(2).any(|pair|pair[0].min_prompt_tokens==pair[1].min_prompt_tokens){return Err(format!("duplicate tier for {catalog_id}"));}
        let hash=digest(&(&catalog_id,&model,base,&overrides))?;
        rules.push(DynamicPriceRule{rule_id:format!("openrouter:{catalog_id}:{}",&hash[..8]),catalog_id,model,rates:base,overrides});
    }
    rules.sort_by(|left,right|left.catalog_id.cmp(&right.catalog_id));
    if rules.is_empty(){return Err("no usable pricing rules".into());}
    if rules.windows(2).any(|pair|pair[0].catalog_id==pair[1].catalog_id){return Err("ambiguous catalog ID".into());}
    Ok(PricingCatalog{source:"openrouter".into(), fetched_at_ms,content_hash:digest(&rules)?,rules})
}

pub fn save_cached_catalog(data_dir:&Path,catalog:&PricingCatalog)->Result<(),String>{
    let bytes=serde_json::to_vec(catalog).map_err(|err|err.to_string())?;
    if bytes.len()>LIMIT || catalog.rules.is_empty(){return Err("empty or oversized cache".into());}
    fs::create_dir_all(data_dir).map_err(|err|err.to_string())?;
    let (temp,mut file)=loop {
        let id=TEMP_ID.fetch_add(1,Ordering::Relaxed);
        let temp=data_dir.join(format!(".{CACHE}.{}.{id}.tmp",std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&temp){
            Ok(file)=>break (temp,file),
            Err(err) if err.kind()==std::io::ErrorKind::AlreadyExists=>continue,
            Err(err)=>return Err(err.to_string()),
        }
    };
    let written=file.write_all(&bytes).and_then(|()|file.sync_all());
    drop(file);
    written.and_then(|()|fs::rename(&temp,data_dir.join(CACHE))).map_err(|err|{let _=fs::remove_file(temp);err.to_string()})
}

pub fn fetch_and_cache_pricing(data_dir:&Path,now_ms:i64)->Result<PricingCatalog,String>{
    let raw=https_get(OPENROUTER_MODELS_URL,&FetchPolicy{allowed_hosts:&["openrouter.ai"], max_bytes:LIMIT,max_redirects:0,timeout_ms:10_000,user_agent:"TokenPulse",accept:Some("application/json")})?;
    let catalog=parse_openrouter_models_json(&raw,now_ms)?;
    save_cached_catalog(data_dir,&catalog)?;
    Ok(catalog)
}

#[cfg(test)] mod tests {
    use super::*;
    use serde_json::json;
    #[test] fn normalized_catalog(){
        let mut data=vec![json!({"id":"Z/Example","pricing":{"prompt":"1e-6","completion":"2e-6","input_cache_read":"0","overrides":[{"min_prompt_tokens":272000,"prompt":"4e-6","completion":"6e-6","input_cache_write":"1e-6"},{"min_prompt_tokens":10,"prompt":"0","completion":"0"}]}}),json!({"id":"a/m","pricing":{"prompt":"0","completion":"0"}}),json!({"id":"a/m:free","pricing":{"prompt":"0","completion":"0"}}),json!({"id":"a/bad","pricing":{"prompt":"-1","completion":"0"}}),json!({"id":"missing"})];
        let parse=|data:&[Value],time|parse_openrouter_models_json(&serde_json::to_vec(&json!({"data":data})).unwrap(),time).unwrap();
        let catalog=parse(&data,1);
        data.reverse();
        assert_eq!(catalog.content_hash,parse(&data,90).content_hash);
        assert_eq!(catalog.rules.len(),2);
        let rule=&catalog.rules[1];
        assert_eq!((&*rule.model,&*rule.catalog_id),("example","z/example"));
        assert_eq!(rule.rule_id.strip_prefix("openrouter:z/example:").unwrap().len(),8);
        assert_eq!((rule.rates.input,rule.rates.cache_read),(1_000_000,Some(0)));
        assert_eq!(rule.overrides[0].min_prompt_tokens,10);
        assert_eq!(rule.overrides[1].rates.cache_write,Some(1_000_000));
        assert!(parse_openrouter_models_json(br#"{"data":[]}"#,0).is_err());
        data.last_mut().unwrap()["pricing"]["prompt"]=json!("3e-6");
        assert_ne!(catalog.content_hash,parse(&data,1).content_hash);
    }
    #[test] fn cache_boundaries_and_atomic_replacement(){
        let mut catalog=parse_openrouter_models_json(br#"{"data":[{"id":"p/m","pricing":{"prompt":"0","completion":"0"}}]}"#,1).unwrap();
        for (now,fresh) in [(0,false),(1,true),(PRICING_CACHE_TTL_MS,true),(PRICING_CACHE_TTL_MS+1,false)]{assert_eq!(is_cache_fresh(&catalog,now),fresh);}
        catalog.fetched_at_ms=i64::MIN;assert!(!is_cache_fresh(&catalog,i64::MAX));
        let dir=std::env::temp_dir().join(format!("tokenpulse-cache-test-{}-{}",std::process::id(),TEMP_ID.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&dir).unwrap();
        for time in [3,4] {catalog.fetched_at_ms=time;save_cached_catalog(&dir,&catalog).unwrap();assert_eq!(load_cached_catalog(&dir),Some(catalog.clone()));}
        let file=dir.join(CACHE);File::create(&file).unwrap().set_len(LIMIT as u64+1).unwrap();assert!(load_cached_catalog(&dir).is_none());
        fs::remove_file(file).unwrap();fs::remove_dir(dir).unwrap();
    }
}
