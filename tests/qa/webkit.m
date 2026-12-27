// Link the same Objective-C implementation used by the application. Only
// replace the enclosing NSWindow in this standalone test, never show it.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <Quartz/Quartz.h>
#import <PDFKit/PDFKit.h>
@interface MGHiddenWindow : NSWindow
@end
@implementation MGHiddenWindow
-(void)makeKeyAndOrderFront:(id)sender {}
@end
#define NSWindow MGHiddenWindow
#import "../../src/mac.m"
#undef NSWindow

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        NSData *input=NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
        NSString *html=[[NSString alloc] initWithData:input encoding:NSUTF8StringEncoding];
        if(!html.length)return 2;
        mg_html("MailGull WK test",html.UTF8String);
        NSWindow *panel=previewController().panels.lastObject;
        WKWebView *view=(WKWebView*)panel.contentView;
        if(!view || panel.visible || !view.navigationDelegate ||
           view.configuration.websiteDataStore.isPersistent ||
           view.configuration.defaultWebpagePreferences.allowsContentJavaScript ||
           view.configuration.preferences.javaScriptCanOpenWindowsAutomatically)return 3;
        NSDate *end=[NSDate dateWithTimeIntervalSinceNow:18];
        __block BOOL checked=NO, valid=NO;
        while(end.timeIntervalSinceNow>0 && (view.loading || !view.URL)) {
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]];
        }
        if(![view.URL.absoluteString isEqualToString:@"about:blank"] || view.loading)return 4;
        // A host-side assertion in an isolated content world. No script or
        // handler from the email is allowed to run in the page world.
        NSString *check=@"document.body.textContent.includes('费用已报销')"
            " && document.body.querySelector('strong')?.textContent === 'MG-8071'"
            " && document.body.textContent.includes('外部图片')"
            " && !document.querySelector('script,svg,form,iframe,[onclick],[onload],link')"
            " && document.images.length === 1 && document.images[0].naturalWidth === 1"
            " && document.images[0].src.startsWith('data:image/gif;')"
            " && document.links.length === 1 && document.links[0].protocol === 'https:'"
            " && document.querySelector('meta[http-equiv]')?.content.includes(\"default-src 'none'\")";
        [view evaluateJavaScript:check inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld
              completionHandler:^(id result,NSError *error) {
            checked=YES;
            valid=error==nil && [result isEqual:@YES];
            if(error)fprintf(stderr,"WK error %ld\n",(long)error.code);
        }];
        while(!checked && end.timeIntervalSinceNow>0) {
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]];
        }
        if(!valid)return 5;
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.35]];
        if(![view.URL.absoluteString isEqualToString:@"about:blank"] || panel.visible)return 6;
        [panel close];
        return 0;
    }
}
