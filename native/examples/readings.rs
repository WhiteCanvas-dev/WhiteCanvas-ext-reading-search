// 読みを確かめる: 1 行に 1 つの文字を標準入力で渡すと、作った読みの言い方を出す。
//   cargo run --example readings -- <辞書のフォルダ> < names.txt
#[path = "../src/kana.rs"]
mod kana;
#[allow(dead_code)]
#[path = "../src/reading.rs"]
mod reading;

use std::io::BufRead;

fn main() {
    let dir = std::env::args().nth(1).expect("辞書のフォルダを渡してください");
    let mut r = reading::Reader::open(std::path::Path::new(&dir)).expect("辞書を読めません");
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        println!("{line}\t{}", r.variants(line.trim()).join(" | "));
    }
}
