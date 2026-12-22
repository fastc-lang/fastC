// A Rust host linking two fastC libraries (#307).

#[repr(C)]
struct CapRand {
    fc_empty: u8,
}

#[repr(C)]
struct CssRule {
    weight: i32,
    width: u32,
}

unsafe extern "C" {
    fn css_sum(n: i32) -> i32;
    fn css_text_len() -> i32;
    fn css_rule(c: *const CapRand, seed: u32) -> CssRule;
    fn html_sum(n: i32) -> i32;
    fn html_text_len() -> i32;
    fn html_seed(c: *const CapRand, seed: u32);
    fn html_next(c: *const CapRand) -> u32;
}

fn main() {
    let cap = CapRand { fc_empty: 0 };
    unsafe {
        html_seed(&cap, 9);
        let rule = css_rule(&cap, 7);
        let a = html_next(&cap);
        html_seed(&cap, 9);
        let b = html_next(&cap);
        let again = css_rule(&cap, 7);
        println!(
            "css_sum={} html_sum={} css_len={} html_len={} weight={} same_stream={}",
            css_sum(5),
            html_sum(5),
            css_text_len(),
            html_text_len(),
            rule.weight,
            i32::from(rule.width == again.width && a == b)
        );
    }
}
