/* A C host linking two fastC libraries (#307). The fastC headers come
 * first: the runtime they include sets the feature-test macros the
 * system headers depend on. */
#include "css.h"
#include "html.h"

#include <stdio.h>

int main(void) {
    CapRand cap = {0};
    html_seed(&cap, 9u);
    CssRule rule = css_rule(&cap, 7u);
    uint32_t a = html_next(&cap);
    html_seed(&cap, 9u);
    uint32_t b = html_next(&cap);
    CssRule again = css_rule(&cap, 7u);
    printf("css_sum=%d html_sum=%d css_len=%d html_len=%d weight=%d same_stream=%d\n",
           (int)css_sum(5), (int)html_sum(5), (int)css_text_len(), (int)html_text_len(),
           (int)rule.weight, (int)(rule.width == again.width && a == b));
    return 0;
}
