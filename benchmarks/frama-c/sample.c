#include <stdint.h>
#define FC_INTERNAL static

/*@
  assigns \nothing;
  ensures PO_ef752fbe93: \result >= a;
  ensures PO_f662eec02f: \result >= b;
*/
FC_INTERNAL int32_t pick_larger(int32_t a, int32_t b) {
#line 29 "ensures_demo.fc"
    if (a > b) {
#line 30 "ensures_demo.fc"
        int32_t __ensures_result = a;
        return __ensures_result;
    }
#line 32 "ensures_demo.fc"
    int32_t __ensures_result = b;
    return __ensures_result;
}

/*@
  requires w >= 0;
  requires w <= 1000;
  requires h >= 0;
  requires h <= 1000;
  assigns \nothing;
  ensures PO_58b322f601: \result >= 0;
  ensures PO_364a5467e5: \result <= 1000000;
*/
FC_INTERNAL int32_t g0_area(int32_t w, int32_t h) {
#line 12 "main.fc"
    int32_t __ensures_result = ((w * h));
    return __ensures_result;
}

/*@
  requires amount >= 0;
  requires amount <= balance;
  assigns \nothing;
  ensures PO_c3da1e9354: \result >= 0;
*/
FC_INTERNAL int32_t g0_withdraw(int32_t balance, int32_t amount) {
#line 19 "main.fc"
    int32_t __ensures_result = ((balance - amount));
    return __ensures_result;
}

/*@
  requires x >= 0;
  requires x <= 1000;
  assigns \nothing;
  ensures PO_0c1dc80ccd: \result >= x;
*/
FC_INTERNAL int32_t g0_grow(int32_t x) {
#line 32 "main.fc"
    int32_t __ensures_result = ((x + 1));
    return __ensures_result;
}
