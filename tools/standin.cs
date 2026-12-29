// Answers in NVIDIA's place while the scripts run, on this PC only. Paths carry the real host first.
using System; using System.Collections.Generic; using System.IO; using System.Net; using System.Net.Sockets; using System.Text; using System.Threading;
public class StandIn {
  public volatile string Mode = "ok"; public volatile string Limits; public string Models, Functions, User = "sample";
  public readonly List<string> Log = new List<string>(); public readonly int Port; readonly TcpListener l;
  public StandIn(string models, string functions) {
    Models = models; Functions = functions; Limits = Copy("Up to 40 rpm", "10,000 requests per day");
    l = new TcpListener(IPAddress.Loopback, 0); l.Start(); Port = ((IPEndPoint)l.LocalEndpoint).Port;
    new Thread(() => { try { while (true) { var c = l.AcceptTcpClient(); new Thread(() => { try { Serve(c); } catch { } finally { c.Close(); } }) { IsBackground = true }.Start(); } } catch { } }) { IsBackground = true }.Start(); }
  public void Stop() { l.Stop(); }
  public static string Copy(string minute, string day) { return "{\"rateLimits\":{\"requestsPerMinute\":\"" + minute + "\",\"requestsPerDay\":\"" + day + "\",\"details\":\"sample\"}}"; }
  void Serve(TcpClient c) {
    if (Mode == "offline") return;
    var s = c.GetStream(); s.ReadTimeout = 3000; var head = new StringBuilder(); int b;
    while (!head.ToString().EndsWith("\r\n\r\n") && (b = s.ReadByte()) >= 0) head.Append((char)b);
    string h = head.ToString(), first = h.Split('\r')[0], path = first.Split(' ')[1]; int n = 0; string auth = "";
    foreach (var line in h.Split(new[] { "\r\n" }, StringSplitOptions.None)) { if (line.ToLower().StartsWith("content-length:")) n = int.Parse(line.Substring(15)); if (line.ToLower().StartsWith("authorization:")) auth = " with key"; }
    var body = new byte[n]; for (int got = 0; got < n;) { int r = s.Read(body, got, n - got); if (r <= 0) break; got += r; }
    lock (Log) Log.Add(first.Split(' ')[0] + " " + path + auth);
    string code = "200 OK", text = "{}", extra = "";
    if (path.Contains("/get-caller-info")) {
      if (Mode == "refused") { code = "401 Unauthorized"; } else if (Mode == "wait") { code = "429 Too Many Requests"; extra = "Retry-After: 120\r\n"; }
      else if (Mode == "broken") { text = "<html>maintenance</html>"; } else if (Mode == "error") { code = "500 Internal Server Error"; }
      else if (Mode == "redirect") { code = "302 Found"; extra = "Location: http://127.0.0.1:" + Port + "/elsewhere\r\n"; }
      else text = "{\"userId\":\"" + User + "\",\"type\":\"PERSONAL_KEY\",\"products\":[\"ai-foundations\"],\"user\":{\"email\":\"someone@example.com\"}}"; }
    else if (path.Contains("/developer-programs")) text = "{\"isRdpMember\":true}";
    else if (path.Contains("/nvcf/functions")) text = Functions;
    else if (path.Contains("/copy.yaml")) { text = Limits; if (Mode == "nolimits") { code = "500 Internal Server Error"; text = ""; } }
    else if (path.EndsWith("/v1/models")) text = Models;
    else code = "404 Not Found";
    var data = Encoding.UTF8.GetBytes(text); var top = Encoding.ASCII.GetBytes("HTTP/1.1 " + code + "\r\nContent-Type: application/json\r\nContent-Length: " + data.Length + "\r\n" + extra + "Connection: close\r\n\r\n");
    s.Write(top, 0, top.Length); s.Write(data, 0, data.Length); s.Flush(); }
}
