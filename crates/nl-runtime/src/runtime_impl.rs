#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::time::{SystemTime, UNIX_EPOCH};

pub type NlResult<T> = Result<T, String>;

pub fn nl_print(s: &str) {
    print!("{s}");
    let _ = io::stdout().flush();
}

pub fn nl_println(s: &str) {
    println!("{s}");
}

pub fn nl_read_line() -> Result<String, String> {
    let mut buf = String::new();
    io::stdin()
        .read_line(&mut buf)
        .map_err(|e| format!("stdin read error: {e}"))?;
    if buf.ends_with('\n') {
        buf.pop();
        if buf.ends_with('\r') {
            buf.pop();
        }
    }
    Ok(buf)
}

pub fn nl_args() -> Vec<String> {
    std::env::args().collect()
}

pub fn nl_str_len(s: &str) -> i64 {
    s.chars().count() as i64
}

pub fn nl_str_contains(haystack: &str, needle: &str) -> bool {
    haystack.contains(needle)
}

pub fn nl_str_split(s: &str, sep: &str) -> Vec<String> {
    s.split(sep).map(|part| part.to_string()).collect()
}

pub fn nl_str_trim(s: &str) -> String {
    s.trim().to_string()
}

pub fn nl_str_upper(s: &str) -> String {
    s.to_uppercase()
}

pub fn nl_str_lower(s: &str) -> String {
    s.to_lowercase()
}

pub fn nl_str_replace(s: &str, from: &str, to: &str) -> String {
    s.replace(from, to)
}

pub fn nl_to_string<T: std::fmt::Display>(val: T) -> String {
    val.to_string()
}

pub fn nl_parse_int(s: &str) -> Result<i64, String> {
    s.trim()
        .parse::<i64>()
        .map_err(|e| format!("failed to parse int `{s}`: {e}"))
}

pub fn nl_parse_float(s: &str) -> Result<f64, String> {
    s.trim()
        .parse::<f64>()
        .map_err(|e| format!("failed to parse float `{s}`: {e}"))
}

pub fn nl_list_len<T>(list: &[T]) -> i64 {
    list.len() as i64
}

pub fn nl_list_push<T: Clone>(list: &[T], item: T) -> Vec<T> {
    let mut out = list.to_vec();
    out.push(item);
    out
}

pub fn nl_list_get<T: Clone>(list: &[T], index: i64) -> Option<T> {
    if index < 0 {
        return None;
    }
    list.get(index as usize).cloned()
}

pub fn nl_list_join(list: &[String], sep: &str) -> String {
    list.join(sep)
}

pub fn nl_list_sort<T: Clone + Ord>(list: &[T]) -> Vec<T> {
    let mut out = list.to_vec();
    out.sort();
    out
}

pub fn nl_list_contains<T: PartialEq>(list: &[T], item: &T) -> bool {
    list.iter().any(|x| x == item)
}

pub fn nl_map_len<K, V>(map: &BTreeMap<K, V>) -> i64 {
    map.len() as i64
}

pub fn nl_map_get<K: Ord, V: Clone>(map: &BTreeMap<K, V>, key: &K) -> Option<V> {
    map.get(key).cloned()
}

pub fn nl_map_insert<K: Ord + Clone, V: Clone>(
    map: &BTreeMap<K, V>,
    key: K,
    value: V,
) -> BTreeMap<K, V> {
    let mut out = map.clone();
    out.insert(key, value);
    out
}

pub fn nl_map_contains_key<K: Ord, V>(map: &BTreeMap<K, V>, key: &K) -> bool {
    map.contains_key(key)
}

pub fn nl_map_keys<K: Clone + Ord, V>(map: &BTreeMap<K, V>) -> Vec<K> {
    map.keys().cloned().collect()
}

pub fn nl_abs_int(x: i64) -> i64 {
    x.saturating_abs()
}

pub fn nl_abs_float(x: f64) -> f64 {
    x.abs()
}

pub fn nl_min_int(a: i64, b: i64) -> i64 {
    a.min(b)
}

pub fn nl_max_int(a: i64, b: i64) -> i64 {
    a.max(b)
}

pub fn nl_min_float(a: f64, b: f64) -> f64 {
    a.min(b)
}

pub fn nl_max_float(a: f64, b: f64) -> f64 {
    a.max(b)
}

pub fn nl_sqrt(x: f64) -> f64 {
    x.sqrt()
}

pub fn nl_pow(base: f64, exp: f64) -> f64 {
    base.powf(exp)
}

pub fn nl_floor(x: f64) -> f64 {
    x.floor()
}

pub fn nl_ceil(x: f64) -> f64 {
    x.ceil()
}

pub fn nl_round(x: f64) -> f64 {
    x.round()
}

pub fn nl_fs_read_text(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("fs_read_text(`{path}`): {e}"))
}

pub fn nl_fs_write_text(path: &str, content: &str) -> Result<(), String> {
    std::fs::write(path, content).map_err(|e| format!("fs_write_text(`{path}`): {e}"))
}

pub fn nl_fs_append_text(path: &str, content: &str) -> Result<(), String> {
    use std::fs::OpenOptions;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("fs_append_text(`{path}`): {e}"))?;
    file.write_all(content.as_bytes())
        .map_err(|e| format!("fs_append_text(`{path}`): {e}"))
}

pub fn nl_fs_exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

pub fn nl_env_get(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

pub fn nl_time_now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn nl_assert(cond: bool, msg: &str) {
    if !cond {
        panic!("NL assertion failed: {msg}");
    }
}

pub fn nl_exit(code: i64) -> ! {
    std::process::exit(code as i32)
}

pub trait NlAdd {
    fn nl_add(self, rhs: Self) -> Self;
}

impl NlAdd for i64 {
    fn nl_add(self, rhs: Self) -> Self {
        self + rhs
    }
}

impl NlAdd for f64 {
    fn nl_add(self, rhs: Self) -> Self {
        self + rhs
    }
}

impl NlAdd for String {
    fn nl_add(self, rhs: Self) -> Self {
        format!("{self}{rhs}")
    }
}

pub trait NlNumOps {
    fn nl_abs(self) -> Self;
    fn nl_min(self, rhs: Self) -> Self;
    fn nl_max(self, rhs: Self) -> Self;
}

impl NlNumOps for i64 {
    fn nl_abs(self) -> Self {
        self.saturating_abs()
    }
    fn nl_min(self, rhs: Self) -> Self {
        self.min(rhs)
    }
    fn nl_max(self, rhs: Self) -> Self {
        self.max(rhs)
    }
}

impl NlNumOps for f64 {
    fn nl_abs(self) -> Self {
        self.abs()
    }
    fn nl_min(self, rhs: Self) -> Self {
        self.min(rhs)
    }
    fn nl_max(self, rhs: Self) -> Self {
        self.max(rhs)
    }
}

pub trait NlIndex<Idx> {
    type Output;
    fn nl_index(&self, idx: Idx) -> Self::Output;
}

impl<T: Clone> NlIndex<i64> for Vec<T> {
    type Output = T;
    fn nl_index(&self, idx: i64) -> Self::Output {
        if idx < 0 || (idx as usize) >= self.len() {
            panic!("NL list index {idx} out of bounds (len {})", self.len());
        }
        self[idx as usize].clone()
    }
}

impl<K: Ord + std::fmt::Debug, V: Clone> NlIndex<K> for BTreeMap<K, V> {
    type Output = V;
    fn nl_index(&self, idx: K) -> Self::Output {
        self.get(&idx)
            .cloned()
            .unwrap_or_else(|| panic!("NL map key {:?} not found", idx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_string_and_list_ops() {
        assert_eq!(nl_str_len("hello"), 5);
        assert_eq!(nl_str_split("a,b,c", ","), vec!["a", "b", "c"]);
        let xs = vec![3, 1, 2];
        assert_eq!(nl_list_sort(&xs), vec![1, 2, 3]);
        assert_eq!(nl_list_get(&xs, 1), Some(1));
        assert_eq!(nl_list_get(&xs, 9), None);
    }
}
