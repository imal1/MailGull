// Exercise the app's actual bridge with process-local substitutes for modal
// dialogs, the system browser and the login keychain.
#import <AppKit/AppKit.h>
#import <Security/Security.h>
#import <CoreServices/CoreServices.h>
#import <WebKit/WebKit.h>
#import <UserNotifications/UserNotifications.h>
#import <Quartz/Quartz.h>
#import <PDFKit/PDFKit.h>
#import <assert.h>

static NSData *saved;
static NSDictionary *query(CFDictionaryRef raw) {
    NSDictionary *q = (__bridge NSDictionary *)raw;
    assert([q[(__bridge id)kSecClass] isEqual:(__bridge id)kSecClassGenericPassword]);
    assert([q[(__bridge id)kSecAttrService] isEqual:@"app.mailgull.mac"]);
    assert([q[(__bridge id)kSecAttrAccount] isEqual:@"bridge-test"]);
    assert([q[(__bridge id)kSecAttrSynchronizable] isEqual:@NO]);
    return q;
}
static OSStatus updateItem(CFDictionaryRef q, CFDictionaryRef fields) {
    query(q);
    if (!saved) return errSecItemNotFound;
    saved = ((__bridge NSDictionary *)fields)[(__bridge id)kSecValueData];
    return errSecSuccess;
}
static OSStatus addItem(CFDictionaryRef raw, CFTypeRef *out) {
    NSDictionary *q = query(raw);
    assert([q[(__bridge id)kSecAttrAccessible] isEqual:(__bridge id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly]);
    saved = q[(__bridge id)kSecValueData];
    return errSecSuccess;
}
static OSStatus copyItem(CFDictionaryRef raw, CFTypeRef *out) {
    NSDictionary *q = query(raw);
    assert([q[(__bridge id)kSecReturnData] isEqual:@YES]);
    if (!saved) return errSecItemNotFound;
    *out = CFBridgingRetain(saved);
    return errSecSuccess;
}
static OSStatus removeItem(CFDictionaryRef q) {
    query(q);
    saved = nil;
    return errSecSuccess;
}

static bool cancelled, confirmLink;
static void (^pendingPanel)(NSModalResponse);
static void completePanel(void) {
    assert(pendingPanel);
    void (^callback)(NSModalResponse) = pendingPanel;
    pendingPanel = nil;
    callback(cancelled ? NSModalResponseCancel : NSModalResponseOK);
}
static NSURL *opened;
@interface Dialog : NSObject
@property NSString *title, *nameFieldStringValue, *messageText, *informativeText;
@property BOOL allowsMultipleSelection, canChooseDirectories;
@property (class, readonly) Dialog *sharedWorkspace;
@property (readonly) NSArray<NSURL *> *URLs;
@property (readonly) NSURL *URL;
@end
@implementation Dialog
+(instancetype)openPanel { return [self new]; }
+(instancetype)savePanel { return [self new]; }
+(Dialog *)sharedWorkspace { return [self new]; }
-(BOOL)openURL:(NSURL *)url { opened = url; return YES; }
-(void)addButtonWithTitle:(NSString *)label { assert(label.length > 0); }
-(void)beginWithCompletionHandler:(void (^)(NSModalResponse))completion {
    assert(!pendingPanel);
    if (_title) {
        assert(!_canChooseDirectories);
        assert(_allowsMultipleSelection == [_title isEqual:@"multiple"]);
    } else {
        assert([_nameFieldStringValue isEqual:@"mail.eml"]);
    }
    pendingPanel = [completion copy];
}
-(NSModalResponse)runModal {
    // Only alerts may use a synchronous dialog.
    assert(!_title && !_nameFieldStringValue);
    assert(_messageText.length && _informativeText.length);
    if (confirmLink) return NSAlertSecondButtonReturn;
    return cancelled ? NSModalResponseCancel : NSModalResponseOK;
}
-(NSURL *)URL { return [NSURL fileURLWithPath:@"/tmp/mail.eml"]; }
-(NSArray<NSURL *> *)URLs { return @[self.URL]; }
@end

static BOOL authorized, removed, previewed;
static UNNotificationRequest *lastRequest;
@interface TestNotifications : NSObject
@property (class,readonly) TestNotifications *currentNotificationCenter;
@end
@implementation TestNotifications
+(instancetype)currentNotificationCenter { return [self new]; }
-(void)requestAuthorizationWithOptions:(UNAuthorizationOptions)options
                     completionHandler:(void (^)(BOOL, NSError *))completion {
    assert(options == (UNAuthorizationOptionAlert | UNAuthorizationOptionSound));
    completion(authorized, nil);
}
-(void)addNotificationRequest:(UNNotificationRequest *)request withCompletionHandler:(id)completion {
    lastRequest = request;
}
-(void)removePendingNotificationRequestsWithIdentifiers:(NSArray *)ids {
    assert(ids.count == 1 && [ids.firstObject isEqual:@"reminder"]);
    removed = YES;
}
@end
@interface TestBundle : NSObject
@property (class,readonly) TestBundle *mainBundle;
@property (readonly) NSString *bundleIdentifier;
@end
@implementation TestBundle
+(instancetype)mainBundle { return [self new]; }
-(NSString *)bundleIdentifier { return @"test.mailgull"; }
@end

@interface TestPreview : NSObject
@property id<QLPreviewPanelDataSource> dataSource;
@end
@implementation TestPreview
-(void)reloadData { assert([self.dataSource numberOfPreviewItemsInPreviewPanel:nil] == 1); }
-(void)makeKeyAndOrderFront:(id)sender { previewed = YES; }
@end
@interface QLPreviewPanel (TestPanel)
@property (class,readonly) QLPreviewPanel *testPanel;
@end
@implementation QLPreviewPanel (TestPanel)
+(QLPreviewPanel *)testPanel { return (id)[TestPreview new]; }
@end
@interface Navigation : NSObject
@property WKNavigationType navigationType;
@property NSURLRequest *request;
@end
@implementation Navigation
@end

#define UNUserNotificationCenter TestNotifications
#define NSBundle TestBundle
#define sharedPreviewPanel testPanel
#define SecItemDelete removeItem
#define SecItemAdd addItem
#define SecItemUpdate updateItem
#define SecItemCopyMatching copyItem
#define NSOpenPanel Dialog
#define NSSavePanel Dialog
#define NSAlert Dialog
#define NSWorkspace Dialog
#import "../../src/mac.m"
#import "trace.m"
#undef UNUserNotificationCenter
#undef NSBundle
#undef sharedPreviewPanel
#undef NSWorkspace
#undef NSAlert
#undef NSSavePanel
#undef NSOpenPanel

static void panelResult(void *ctx, char *value) {
    *(char **)ctx = value;
}
static bool receive(void *ctx, const uint8_t *bytes, size_t len, int status) {
    assert(status == 200);
    [(__bridge NSMutableData *)ctx appendBytes:bytes length:len];
    return true;
}
static void transport(NSString *base) {
    NSMutableData *response = [NSMutableData data];
    void *sink = (__bridge void *)response;
    NSString *post = [base stringByAppendingString:@"/post"];
    int result = mg_http("POST", post.UTF8String, "fixture", "text/plain",
                         (const uint8_t *)"mail", 4, receive, sink, true);
    assert(result == 200 && [response isEqual:[@"accepted" dataUsingEncoding:NSUTF8StringEncoding]]);
    response.length = 0;
    char *location = NULL;
    NSString *url = [base stringByAppendingString:@"/redirect"];
    result = mg_fetch(url.UTF8String, "application/json", "MailGullTest", receive, sink, &location, true);
    assert(result == 302 && response.length == 0);
    assert([str(location) isEqual:[base stringByAppendingString:@"/blocked"]]);
    free(location);
    result = mg_fetch(base.UTF8String, "application/json", "MailGullTest", receive, sink, NULL, true);
    assert(result == 200 && [response isEqual:[@"{}" dataUsingEncoding:NSUTF8StringEncoding]]);
}

static void positions(void) {
    sqlite3 *db = NULL;
    assert(sqlite3_open(":memory:", &db) == SQLITE_OK);
    assert(mg_fts(db) == SQLITE_OK);
    assert(sqlite3_exec(db, "CREATE VIRTUAL TABLE inbox USING fts5(body);"
                            "INSERT INTO inbox VALUES('b a b'),('a c b'),('b a');",
                        NULL, NULL, NULL) == SQLITE_OK);
    sqlite3_stmt *s = NULL;
    assert(sqlite3_prepare_v2(db, "SELECT mailgull_ordered(inbox,0),mailgull_ordered(inbox) "
                                  "FROM inbox WHERE inbox MATCH 'a AND b' ORDER BY rowid",
                             -1, &s, NULL) == SQLITE_OK);
    for (int i = 0; i < 3; ++i) {
        assert(sqlite3_step(s) == SQLITE_ROW);
        assert(sqlite3_column_int(s, 0) == (i == 0));
        assert(sqlite3_column_int(s, 1) == 0);
    }
    assert(sqlite3_step(s) == SQLITE_DONE);
    sqlite3_finalize(s);
    sqlite3_close(db);
}

static void notifications(void) {
    authorized = NO;
    mg_notify("title","content","immediate",0);
    assert(!lastRequest);
    authorized = YES;
    mg_notify("title","content","immediate",0);
    assert([lastRequest.identifier isEqual:@"immediate"] && !lastRequest.trigger);
    assert([lastRequest.content.title isEqual:@"title"] && [lastRequest.content.body isEqual:@"content"]);
    mg_notify("title","content","reminder",0.1);
    assert([lastRequest.identifier isEqual:@"reminder"]);
    UNTimeIntervalNotificationTrigger *trigger = (id)lastRequest.trigger;
    assert(trigger.timeInterval == 1 && !trigger.repeats);
    mg_cancel_notification("reminder");
    assert(removed);
}
static void links(void) {
    Navigation *action = [Navigation new];
    WKWebView *view = [[WKWebView alloc] initWithFrame:NSZeroRect];
    for (NSString *target in @[@"http://example.test/",@"file:///tmp/private",@"https://example.test/ok"]) {
        for (int i = 0; i < 3; ++i) {
            opened = nil;
            confirmLink = i == 2;
            action.navigationType = i == 0 ? WKNavigationTypeOther : WKNavigationTypeLinkActivated;
            action.request = [NSURLRequest requestWithURL:[NSURL URLWithString:target]];
            __block NSUInteger decisions = 0;
            [previewController() webView:view decidePolicyForNavigationAction:(id)action
                decisionHandler:^(WKNavigationActionPolicy policy) {
                    assert(policy == WKNavigationActionPolicyCancel);
                    ++decisions;
                }];
            assert(decisions == 1);
            if (i == 2 && [target hasPrefix:@"https:"]) assert([opened.absoluteString isEqual:target]);
            else assert(!opened);
        }
    }
}

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        assert(argc == 3);
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        char *out = NULL;
        assert(mg_secret("bridge-test", "", &out, 0) == errSecItemNotFound);
        assert(mg_secret("bridge-test", "first", NULL, 1) == 0);
        assert(mg_secret("bridge-test", "更新", NULL, 1) == 0);
        assert(mg_secret("bridge-test", "", &out, 0) == 0 && !strcmp(out, "更新"));
        free(out);
        assert(mg_secret("bridge-test", "", NULL, 2) == 0 && !saved);
        cancelled = true;
        out = "pending";
        mg_save("mail.eml", &out, panelResult);
        assert(out && !strcmp(out, "pending"));
        completePanel();
        assert(!out);
        out = "pending";
        mg_pick("single", true, &out, panelResult);
        assert(out && !strcmp(out, "pending"));
        completePanel();
        assert(!out);
        cancelled = false;
        mg_pick("multiple", false, &out, panelResult);
        assert(!out);
        completePanel();
        assert([str(out) containsString:@"mail.eml"]);
        free(out);
        out = NULL;
        mg_save("mail.eml", &out, panelResult);
        assert(!out);
        completePanel();
        assert(!strcmp(out, "/tmp/mail.eml"));
        free(out);
        assert(mg_open_url("https://example.test/mail") && [opened.host isEqual:@"example.test"]);
        mg_startup_error("isolated fixture");
        mg_badge(1);
        mg_badge(0);
        assert(mg_quarantine(argv[2]));
        const char *html = "<p id='item'>Hello<!--ignore--><b>邮件</b></p>";
        out = mg_document((const uint8_t *)html, strlen(html));
        assert([str(out) containsString:@"item"] && [str(out) containsString:@"邮件"] && ![str(out) containsString:@"ignore"]);
        free(out);
        assert(!mg_document(NULL, 0) && !mg_pdf(NULL, 0));
        PDFDocument *pdf = [PDFDocument new];
        [pdf insertPage:[PDFPage new] atIndex:0];
        NSData *data = pdf.dataRepresentation;
        out = mg_pdf(data.bytes, data.length);
        assert(out && strchr(out, '\n'));
        free(out);
        assert(mg_ical_time("19700101T000000", "UTC") == 0);
        assert(mg_ical_time("19700101T000000", "Invalid/Zone") == INT64_MIN);
        assert(mg_ical_time("not-a-date", "UTC") == INT64_MIN);
        mg_trace(1, true);
        positions();
        mg_trace(1, false);
        transport(str(argv[1]));
        MGPreview *owner = previewController();
        assert([owner numberOfPreviewItemsInPreviewPanel:nil] == 0);
        links();
        notifications();
        mg_preview(argv[2]);
        assert(previewed && [owner.file.path isEqualToString:str(argv[2])]);
        assert([owner numberOfPreviewItemsInPreviewPanel:nil] == 1);
        assert([owner previewPanel:nil previewItemAtIndex:0] == owner.file);
    }
    return 0;
}
