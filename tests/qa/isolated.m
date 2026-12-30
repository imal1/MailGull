// Compile the normal bridge. The hidden test window records OS interactions
// in its empty, per-process home. Never open a real picker, browser or remote
// HTTP connection in that process. Loopback model requests still use NSURLSession.
#define mg_secret real_secret
#define mg_startup_error real_startup_error
#define mg_quarantine real_quarantine
#define mg_pick real_pick
#define mg_save real_save
#define mg_open_url real_open_url
#define mg_html real_html
#define mg_menu_create real_menu_create
#define mg_menu_update real_menu_update
#define mg_menu_destroy real_menu_destroy
#define mg_thread_create real_thread_create
#define mg_thread_layout real_thread_layout
#define mg_thread_update real_thread_update
#define mg_thread_destroy real_thread_destroy
#define mg_preview real_preview
#define mg_http real_http
#define mg_fetch real_fetch
#define mg_fetch_image real_fetch_image
#define mg_notify real_notify
#define mg_cancel_notification real_cancel_notification
#include "../../src/mac.m"
#import "trace.m"
#undef mg_secret
#undef mg_startup_error
#undef mg_quarantine
#undef mg_pick
#undef mg_save
#undef mg_open_url
#undef mg_html
#undef mg_menu_create
#undef mg_menu_update
#undef mg_menu_destroy
#undef mg_thread_create
#undef mg_thread_layout
#undef mg_thread_update
#undef mg_thread_destroy
#undef mg_preview
#undef mg_http
#undef mg_fetch
#undef mg_fetch_image
#undef mg_notify
#undef mg_cancel_notification

// The isolated libtest child runs without a native AppKit event loop.
static bool platformTest(void) {
    return getenv("MAILGULL_QA_PLATFORM") != NULL;
}
static bool isolated(void) {
    @autoreleasepool {
        return platformTest() || [NSProcessInfo.processInfo.arguments containsObject:@"--ui-test"];
    }
}
static NSString *path(NSString *name) {
    return [str(getenv("MAILGULL_HOME")) stringByAppendingPathComponent:name];
}
static void record(NSString *name, NSString *value) {
    [value writeToFile:path(name) atomically:YES encoding:NSUTF8StringEncoding error:NULL];
}
int mg_secret(const char *key, const char *value, char **result, int op) {
    if (!isolated()) return real_secret(key, value, result, op);
    return op == 1 ? errSecInteractionNotAllowed : errSecItemNotFound;
}
void mg_startup_error(const char *message) {
    if (!isolated()) { real_startup_error(message); return; }
    @autoreleasepool { record(@"qa-startup-error", str(message)); }
}
bool mg_quarantine(const char *file) {
    return !platformTest() && real_quarantine(file);
}
static void completeSelection(void *ctx, PanelDone done, char *result) {
    if (platformTest()) {
        done(ctx, result);
        return;
    }
    // Synchronous input-source notifications re-enter GPUI during panel creation.
    // Dispatch the actual selection later, like the AppKit completion handler.
    [NSNotificationCenter.defaultCenter
        postNotificationName:NSTextInputContextKeyboardSelectionDidChangeNotification object:nil];
    dispatch_async(dispatch_get_main_queue(), ^{ done(ctx, result); });
}
void mg_pick(const char *title, bool single, void *ctx, PanelDone done) {
    if (!isolated()) { real_pick(title, single, ctx, done); return; }
    @autoreleasepool {
        completeSelection(ctx,done,copyString([NSString stringWithContentsOfFile:path(@"qa-selection.json")
                                                    encoding:NSUTF8StringEncoding error:NULL]));
    }
}
void mg_save(const char *name, void *ctx, PanelDone done) {
    if (!isolated()) { real_save(name, ctx, done); return; }
    @autoreleasepool {
        completeSelection(ctx,done,[NSFileManager.defaultManager fileExistsAtPath:path(@"qa-allow-save")]
                 ? copyString(path(str(name).lastPathComponent)) : NULL);
    }
}
bool mg_open_url(const char *url) {
    if (!isolated()) return real_open_url(url);
    @autoreleasepool { record(@"qa-url", str(url)); }
    return !platformTest();
}
void mg_html(const char *title, const char *html) {
    if (!isolated()) { real_html(title, html); return; }
    @autoreleasepool { record(@"qa-html", str(html)); }
}
// Drive the Rust callback in the isolated test process without a system menu or NSApp.
static MGMenuAction menuAction;
static void *menuContext;
void *mg_menu_create(MGMenuAction send, void *context) {
    if (!platformTest()) return real_menu_create(send, context);
    @autoreleasepool {
        if ([NSFileManager.defaultManager fileExistsAtPath:path(@"qa-menu-unavailable")]) return NULL;
    }
    menuAction = send;
    menuContext = context;
    return context;
}
void mg_menu_update(void *ptr, const char *title, const char *summary, bool syncing, bool attention) {
    if (!platformTest()) { real_menu_update(ptr, title, summary, syncing, attention); return; }
    @autoreleasepool { record(@"qa-menu-title", str(title)); }
}
void mg_menu_destroy(void *ptr) {
    if (!platformTest()) { real_menu_destroy(ptr); return; }
    menuAction = NULL;
    menuContext = NULL;
}
bool qa_menu_choose(int tag) {
    if (!menuAction) return false;
    menuAction(menuContext, tag);
    return true;
}
static NSMutableArray<NSView *> *qaThreadStubs(void) {
    static NSMutableArray *list = nil;
    if (!list) list = [NSMutableArray array];
    return list;
}
void *mg_thread_create(MGResourceHandler resFn, void *resCtx,
                       MGActionCallback actFn, void *actCtx) {
    if (!isolated()) return real_thread_create(resFn, resCtx, actFn, actCtx);
    @autoreleasepool {
        NSView *stub = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 720, 600)];
        [qaThreadStubs() addObject:stub];
        return (__bridge void *)stub;
    }
}
void mg_thread_layout(void *view, float offset, float pad, float top, float radius) {
    if (!isolated()) real_thread_layout(view, offset, pad, top, radius);
}
void mg_thread_update(void *view, const char *payloadJson, const char *remoteToken,
                      const int64_t *msgIds, size_t msgCount) {
    if (!isolated()) { real_thread_update(view, payloadJson, remoteToken, msgIds, msgCount); return; }
    (void)remoteToken; (void)msgIds; (void)msgCount;
    @autoreleasepool { record(@"qa-thread-json", str(payloadJson)); }
}
void mg_thread_destroy(void *view) {
    if (!isolated()) { real_thread_destroy(view); return; }
    @autoreleasepool {
        NSView *stub = (__bridge NSView *)view;
        [qaThreadStubs() removeObject:stub];
    }
}
void mg_preview(const char *file) {
    if (!isolated()) { real_preview(file); return; }
    @autoreleasepool { record(@"qa-preview", str(file)); }
}
void mg_notify(const char *title, const char *body, const char *identifier, double wait) {
    if (!isolated()) { real_notify(title, body, identifier, wait); return; }
    @autoreleasepool { record(@"qa-notification", str(identifier)); }
}

void mg_cancel_notification(const char *identifier) {
    if (!isolated()) real_cancel_notification(identifier);
}

static int respond(const char *method, const char *url, const char *token, Receiver receive, void *ctx) {
    @autoreleasepool {
        NSURL *target = [NSURL URLWithString:str(url)];
        NSString *key = [NSString stringWithFormat:@"%@ %@%@", str(method),target.host,target.path];
        if ([target.query hasPrefix:@"maxResults=1&q="]) key = [key stringByAppendingString:@"?verify"];
        if ([target.query hasSuffix:@"startHistoryId=failed"]) key = [key stringByAppendingString:@"?failed"];
        NSData *input = [NSData dataWithContentsOfFile:path(@"qa-responses.json")];
        NSDictionary *routes = input ? [NSJSONSerialization JSONObjectWithData:input options:0 error:NULL] : nil;
        NSDictionary *route = routes[key];
        if (!route || (route[@"token"] && ![route[@"token"] isEqualToString:str(token)])) {
            record(@"qa-unexpected-request", key);
            return 400;
        }
        int status = route[@"status"] ? [route[@"status"] intValue] : 200;
        if (route[@"body"]) {
            NSData *data = [NSJSONSerialization dataWithJSONObject:route[@"body"] options:0 error:NULL];
            if (!data || !receive(ctx, data.bytes, data.length, status)) return -999;
        }
        return status;
    }
}
int mg_http(const char *method, const char *url, const char *token, const char *type,
            const uint8_t *payload, size_t length, Receiver receive, void *ctx, bool local) {
    if (!isolated() || local)
        return real_http(method, url, token, type, payload, length, receive, ctx, local);
    return respond(method, url, token, receive, ctx);
}
int mg_fetch(const char *url, const char *accept, const char *agent,
             Receiver receive, void *ctx, char **location, bool local) {
    if (!isolated() || local)
        return real_fetch(url, accept, agent, receive, ctx, location, local);
    return respond("GET", url, "", receive, ctx);
}
int mg_fetch_image(const char *url, Receiver receive, void *ctx, char **location) {
    if (!isolated()) return real_fetch_image(url, receive, ctx, location);
    (void)location;
    return respond("GET", url, "", receive, ctx);
}
